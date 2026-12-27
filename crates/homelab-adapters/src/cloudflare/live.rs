//! The Cloudflare v4 REST API.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use async_trait::async_trait;
use homelab_state_core::StateSnapshot;
use reqwest::{Client, Method};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use super::{
    AccessApp, AccessRule, AccessSeat, AccessTarget, Action, Change, CloudflareAdapter,
    CloudflarePlan, DesiredState, DnsRecord, MANAGED_PREFIX, RemoteAccessApp, RemoteAccessGroup,
    RemoteState, Resource, SeatRevocation, plan, plan::available_apps, plan_seat_reclamation,
};
use crate::{AdapterError, config::SelectorError, now};

const API_URL: &str = "https://api.cloudflare.com/client/v4";
const TIMEOUT: Duration = Duration::from_secs(30);
const PAGE_SIZE: usize = 1000;
const DNS_COMMENT: &str = "Managed by homelab-control-planes";

pub struct LiveConfig {
    pub api_url: String,
    pub api_token: SecretString,
    pub account_id: String,
    /// `CF_ACCESS_ALLOWED_IDPS`, comma-separated. When unset, the identity
    /// providers of existing apps are kept and new apps allow all of them.
    pub allowed_idps: Option<BTreeSet<String>>,
    pub client: Client,
}

impl LiveConfig {
    /// # Errors
    ///
    /// If `CLOUDFLARE_API_TOKEN` or `CLOUDFLARE_ACCOUNT_ID` is missing, or no
    /// HTTP client can be created.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, SelectorError> {
        let required = |variable| {
            lookup(variable)
                .filter(|value| !value.trim().is_empty())
                .ok_or(SelectorError::Missing {
                    variable,
                    expected: "a value, because ADAPTER_CLOUDFLARE=live",
                })
        };
        let allowed_idps: BTreeSet<String> = lookup("CF_ACCESS_ALLOWED_IDPS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect();
        Ok(Self {
            api_url: API_URL.to_owned(),
            api_token: required("CLOUDFLARE_API_TOKEN")?.into(),
            account_id: required("CLOUDFLARE_ACCOUNT_ID")?,
            allowed_idps: (!allowed_idps.is_empty()).then_some(allowed_idps),
            client: Client::builder()
                .timeout(TIMEOUT)
                .build()
                .map_err(|e| SelectorError::Setup(e.to_string()))?,
        })
    }
}

/// Applies plans to a real account.
pub struct LiveCloudflareAdapter {
    config: LiveConfig,
    /// Two overlapping syncs would both create what is missing.
    syncing: Mutex<()>,
}

impl LiveCloudflareAdapter {
    #[must_use]
    pub fn new(config: LiveConfig) -> Self {
        Self {
            config,
            syncing: Mutex::new(()),
        }
    }
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<ApiError>,
    #[serde(default)]
    result: Value,
    result_info: Option<ResultInfo>,
}

#[derive(Deserialize)]
struct ApiError {
    code: i64,
    message: String,
}

#[derive(Deserialize)]
struct ResultInfo {
    per_page: Option<usize>,
}

fn failed(message: impl Into<String>) -> AdapterError {
    AdapterError::External {
        system: "Cloudflare",
        message: message.into(),
    }
}

fn read<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, AdapterError> {
    serde_json::from_value(value).map_err(|e| failed(format!("unexpected answer: {e}")))
}

impl LiveCloudflareAdapter {
    fn account(&self, path: &str) -> String {
        format!("/accounts/{}/access/{path}", self.config.account_id)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<Envelope, AdapterError> {
        let mut url = reqwest::Url::parse(&format!("{}{path}", self.config.api_url))
            .map_err(|e| failed(e.to_string()))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let mut request = self
            .config
            .client
            .request(method.clone(), url)
            .bearer_auth(self.config.api_token.expose_secret());
        if let Some(body) = body {
            request = request.json(body);
        }
        let describe = |problem: &str| failed(format!("{method} {path}: {problem}"));
        let response = request
            .send()
            .await
            .map_err(|e| describe(&e.without_url().to_string()))?;
        let status = response.status();
        let envelope: Envelope = response
            .json()
            .await
            .map_err(|_| describe(&format!("HTTP {status}")))?;
        if status.is_success() && envelope.success {
            return Ok(envelope);
        }
        let errors: Vec<String> = envelope
            .errors
            .iter()
            .map(|error| format!("{} ({})", error.message, error.code))
            .collect();
        Err(describe(&format!("HTTP {status}: {}", errors.join("; "))))
    }

    /// All pages of a listing.
    async fn list<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<Vec<T>, AdapterError> {
        let mut items = Vec::new();
        for page in 1_u32.. {
            let query = [
                ("page", page.to_string()),
                ("per_page", PAGE_SIZE.to_string()),
            ];
            let query = query.each_ref().map(|(k, v)| (*k, v.as_str()));
            let envelope = self.send(Method::GET, path, &query, None).await?;
            let batch: Vec<T> = read(envelope.result)?;
            // The server may use smaller pages than it was asked for.
            let page_size = envelope
                .result_info
                .and_then(|info| info.per_page)
                .unwrap_or(PAGE_SIZE);
            let is_last = batch.is_empty() || batch.len() < page_size;
            items.extend(batch);
            if is_last {
                break;
            }
        }
        Ok(items)
    }
}

// --- reading -----------------------------------------------------------------

#[derive(Deserialize)]
struct ApiGroup {
    id: String,
    name: String,
    #[serde(default)]
    include: Vec<Value>,
    #[serde(default)]
    exclude: Vec<Value>,
    #[serde(default)]
    require: Vec<Value>,
}

#[derive(Deserialize)]
struct ApiApp {
    id: String,
    #[serde(default)]
    name: String,
    domain: Option<String>,
    #[serde(default)]
    destinations: Option<Vec<ApiDestination>>,
    #[serde(default)]
    self_hosted_domains: Option<Vec<String>>,
    #[serde(default)]
    policies: Option<Vec<ApiPolicy>>,
    #[serde(default)]
    allowed_idps: Option<BTreeSet<String>>,
}

#[derive(Deserialize)]
struct ApiDestination {
    uri: Option<String>,
}

#[derive(Deserialize)]
struct ApiPolicy {
    decision: String,
    #[serde(default)]
    include: Vec<Value>,
    #[serde(default)]
    exclude: Vec<Value>,
    #[serde(default)]
    require: Vec<Value>,
}

#[derive(Deserialize)]
struct ApiZone {
    id: String,
}

#[derive(Deserialize)]
struct ApiRecord {
    id: String,
    name: String,
    #[serde(rename = "type")]
    record_type: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    proxied: bool,
}

impl ApiRecord {
    fn into_record(self, zone: &str) -> DnsRecord {
        DnsRecord {
            id: self.id,
            hostname: self.name.to_lowercase(),
            zone: zone.to_owned(),
            record_type: self.record_type,
            content: self.content.to_lowercase(),
            proxied: self.proxied,
        }
    }
}

#[derive(Deserialize)]
struct ApiUser {
    #[serde(default)]
    email: String,
    seat_uid: Option<String>,
    access_seat: Option<bool>,
    gateway_seat: Option<bool>,
    last_successful_login: Option<String>,
}

fn parse_target(uri: &str) -> AccessTarget {
    let (hostname, path) = uri
        .split_once('/')
        .map_or((uri, ""), |(hostname, path)| (hostname, path));
    AccessTarget {
        hostname: hostname.to_lowercase(),
        path: (!path.is_empty()).then(|| format!("/{path}")),
    }
}

fn parse_rule(rule: &Value, groups: &BTreeMap<String, String>) -> AccessRule {
    let field = |kind: &str, name: &str| rule.get(kind)?.get(name)?.as_str();
    let email = || Some(AccessRule::Email(field("email", "email")?.to_lowercase()));
    let group = || {
        Some(AccessRule::Group(
            groups.get(field("group", "id")?)?.clone(),
        ))
    };
    email()
        .or_else(group)
        .unwrap_or_else(|| AccessRule::Other(rule.to_string()))
}

impl ApiApp {
    fn into_remote(self, groups: &BTreeMap<String, String>) -> RemoteAccessApp {
        // `destinations` replaces `self_hosted_domains`, which replaces `domain`.
        let uris: Vec<String> = match (self.destinations, self.self_hosted_domains) {
            (Some(all), _) if !all.is_empty() => all.into_iter().filter_map(|d| d.uri).collect(),
            (_, Some(domains)) if !domains.is_empty() => domains,
            _ => self.domain.into_iter().collect(),
        };
        let policies = self.policies.unwrap_or_default();
        let is_plain = |policy: &ApiPolicy| {
            policy.decision == "allow" && policy.exclude.is_empty() && policy.require.is_empty()
        };
        RemoteAccessApp {
            id: self.id,
            name: self.name,
            destinations: uris.iter().map(|uri| parse_target(uri)).collect(),
            has_other_policies: policies.len() > 1 || !policies.iter().all(is_plain),
            rules: policies
                .iter()
                .filter(|policy| is_plain(policy))
                .flat_map(|policy| &policy.include)
                .map(|rule| parse_rule(rule, groups))
                .collect(),
            allowed_idps: self.allowed_idps.unwrap_or_default(),
        }
    }
}

/// Zone name to Cloudflare's zone ID.
type ZoneIds = BTreeMap<String, String>;

impl LiveCloudflareAdapter {
    async fn remote(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<(RemoteState, ZoneIds), AdapterError> {
        let mut remote = RemoteState::default();
        let mut zone_ids = ZoneIds::new();

        let groups: Vec<ApiGroup> = self.list(&self.account("groups")).await?;
        // Of two groups with the same name, only the first is kept. A rule that
        // uses the other must not look right.
        let group_ids: BTreeMap<&str, &str> = groups
            .iter()
            .rev()
            .map(|group| (group.name.as_str(), group.id.as_str()))
            .collect();
        let group_names: BTreeMap<String, String> = group_ids
            .into_iter()
            .map(|(name, id)| (id.to_owned(), name.to_owned()))
            .collect();
        remote.access_groups = groups
            .into_iter()
            .map(|group| RemoteAccessGroup {
                members: group
                    .include
                    .iter()
                    .map(|rule| parse_rule(rule, &group_names))
                    .collect(),
                has_other_rules: !group.exclude.is_empty() || !group.require.is_empty(),
                id: group.id,
                name: group.name,
            })
            .collect();
        let apps: Vec<ApiApp> = self.list(&self.account("apps")).await?;
        remote.access_apps = apps
            .into_iter()
            .map(|app| app.into_remote(&group_names))
            .collect();

        for zone in snapshot.state.system.domains.zones.iter() {
            let query = [("name", zone), ("account.id", &self.config.account_id)];
            let envelope = self.send(Method::GET, "/zones", &query, None).await?;
            let found: Vec<ApiZone> = read(envelope.result)?;
            let Some(ApiZone { id }) = found.into_iter().next() else {
                remote.missing_zones.insert(zone.to_owned());
                continue;
            };
            let records: Vec<ApiRecord> = self.list(&format!("/zones/{id}/dns_records")).await?;
            remote
                .dns_records
                .extend(records.into_iter().map(|record| record.into_record(zone)));
            zone_ids.insert(zone.to_owned(), id);
        }
        Ok((remote, zone_ids))
    }

    async fn seats(&self) -> Result<Vec<AccessSeat>, AdapterError> {
        let users: Vec<ApiUser> = self.list(&self.account("users")).await?;
        users
            .into_iter()
            .filter_map(|user| {
                let uses_gateway = user.gateway_seat.unwrap_or(false);
                let has_seat = user.access_seat.unwrap_or(false) || uses_gateway;
                let seat_uid = user.seat_uid.filter(|uid| has_seat && !uid.is_empty())?;
                let last_seen_at = user
                    .last_successful_login
                    .filter(|time| !time.is_empty())
                    .map(|time| {
                        chrono::DateTime::parse_from_rfc3339(&time)
                            .map(|time| time.timestamp())
                            .map_err(|e| failed(format!("last_successful_login: {e}")))
                    })
                    .transpose();
                Some(last_seen_at.map(|last_seen_at| AccessSeat {
                    seat_uid,
                    email: user.email,
                    last_seen_at,
                    uses_gateway,
                }))
            })
            .collect()
    }

    fn desired(&self, snapshot: &StateSnapshot) -> DesiredState {
        DesiredState {
            allowed_idps: self.config.allowed_idps.clone(),
            ..DesiredState::from_snapshot(snapshot)
        }
    }
}

// --- writing -----------------------------------------------------------------

/// What Cloudflare only reports and does not accept back.
const READ_ONLY_APP_FIELDS: [&str; 5] = ["id", "uid", "aud", "created_at", "updated_at"];

struct Sync<'a> {
    api: &'a LiveCloudflareAdapter,
    desired: &'a DesiredState,
    /// The apps without destinations that somebody else's app covers.
    apps: BTreeMap<String, AccessApp>,
    zone_ids: &'a ZoneIds,
    /// Access group name to ID, including the groups created by this sync.
    group_ids: BTreeMap<String, String>,
}

impl Sync<'_> {
    async fn apply(&mut self, change: &Change) -> Result<(), AdapterError> {
        match (change.resource, change.action) {
            (Resource::AccessGroup, Action::Create | Action::Update) => {
                self.put_group(change).await
            }
            (Resource::AccessApp, Action::Create | Action::Update) => self.put_app(change).await,
            (Resource::AccessGroup, Action::Delete) => self.delete_managed("groups", change).await,
            (Resource::AccessApp, Action::Delete) => self.delete_managed("apps", change).await,
            (Resource::TunnelCname, _) => self.change_cname(change).await,
        }
    }

    /// Creates or replaces the resource of `change` and returns it as saved.
    async fn put(&self, kind: &str, change: &Change, body: &Value) -> Result<Value, AdapterError> {
        let (method, path) = change.remote_id.as_ref().map_or_else(
            || (Method::POST, kind.to_owned()),
            |id| (Method::PUT, format!("{kind}/{id}")),
        );
        let path = self.api.account(&path);
        let saved = self.api.send(method, &path, &[], Some(body)).await?;
        Ok(saved.result)
    }

    async fn put_group(&mut self, change: &Change) -> Result<(), AdapterError> {
        let members = self.desired.access_groups.get(&change.name);
        let include: Vec<Value> = members
            .into_iter()
            .flatten()
            .map(|email| json!({ "email": { "email": email } }))
            .collect();
        let body = json!({
            "name": change.name,
            "include": include,
            "exclude": [],
            "require": [],
        });
        let group: ApiGroup = read(self.put("groups", change, &body).await?)?;
        self.group_ids.insert(change.name.clone(), group.id);
        Ok(())
    }

    fn policies(&self, app: &AccessApp) -> Result<Value, AdapterError> {
        let include = app
            .rules
            .iter()
            .map(|rule| match rule {
                AccessRule::Email(email) => Ok(json!({ "email": { "email": email } })),
                AccessRule::Group(name) => self
                    .group_ids
                    .get(name)
                    .map(|id| json!({ "group": { "id": id } }))
                    .ok_or_else(|| failed(format!("the Access group {name:?} has no ID"))),
                AccessRule::Other(rule) => Err(failed(format!("cannot write the rule {rule}"))),
            })
            .collect::<Result<Vec<_>, _>>()?;
        // An app without policies denies everyone.
        Ok(if include.is_empty() {
            json!([])
        } else {
            json!([{
                "name": "Allowed by homelab-state",
                "decision": "allow",
                "precedence": 1,
                "include": include,
            }])
        })
    }

    async fn put_app(&self, change: &Change) -> Result<(), AdapterError> {
        let Some(app) = self.apps.get(&change.name) else {
            return Err(failed(format!("no definition of {}", change.name)));
        };
        let mut body = match &change.remote_id {
            // An update replaces the whole app, so everything not decided here
            // (identity providers, session length, logo, ...) is sent back.
            Some(id) => {
                let path = self.api.account(&format!("apps/{id}"));
                let current = self.api.send(Method::GET, &path, &[], None).await?;
                let mut current: Map<String, Value> = read(current.result)?;
                for field in READ_ONLY_APP_FIELDS {
                    current.remove(field);
                }
                current.remove("self_hosted_domains");
                current
            }
            None => Map::from_iter([("type".to_owned(), json!("self_hosted"))]),
        };
        let uris: Vec<String> = app.destinations.iter().map(ToString::to_string).collect();
        let destinations: Vec<Value> = uris
            .iter()
            .map(|uri| json!({ "type": "public", "uri": uri }))
            .collect();
        body.insert("name".into(), json!(change.name));
        body.insert("domain".into(), json!(uris.first()));
        body.insert("destinations".into(), json!(destinations));
        body.insert("policies".into(), self.policies(app)?);
        if let Some(idps) = &self.desired.allowed_idps {
            body.insert("allowed_idps".into(), json!(idps));
        }
        self.put("apps", change, &Value::Object(body))
            .await
            .map(drop)
    }

    async fn delete_managed(&self, kind: &str, change: &Change) -> Result<(), AdapterError> {
        let (Some(id), true) = (&change.remote_id, change.name.starts_with(MANAGED_PREFIX)) else {
            return Err(failed(format!("refusing to delete {}", change.name)));
        };
        let path = self.api.account(&format!("{kind}/{id}"));
        self.api
            .send(Method::DELETE, &path, &[], None)
            .await
            .map(drop)
    }

    async fn change_cname(&self, change: &Change) -> Result<(), AdapterError> {
        let zone = self
            .zone_ids
            .iter()
            .filter(|(zone, _)| change.name == **zone || change.name.ends_with(&format!(".{zone}")))
            .max_by_key(|(zone, _)| zone.len());
        let Some((zone, zone_id)) = zone else {
            return Err(failed(format!("no zone for {}", change.name)));
        };
        let records = format!("/zones/{zone_id}/dns_records");
        let Some(id) = &change.remote_id else {
            let body = json!({
                "type": "CNAME",
                "name": change.name,
                "content": self.desired.tunnel_target,
                "proxied": true,
                "ttl": 1,
                "comment": DNS_COMMENT,
            });
            return self
                .api
                .send(Method::POST, &records, &[], Some(&body))
                .await
                .map(drop);
        };

        // The guardrail, checked again on the record as it is now: someone may
        // have pointed it elsewhere since it was listed.
        let path = format!("{records}/{id}");
        let current = self.api.send(Method::GET, &path, &[], None).await?;
        let current = read::<ApiRecord>(current.result)?.into_record(zone);
        if !current.is_owned_by(&self.desired.tunnel_target) || current.hostname != change.name {
            return Err(failed(format!(
                "refusing to change the {} record {}, which does not point to our tunnel",
                current.record_type, current.hostname
            )));
        }
        let (method, body) = match change.action {
            Action::Delete => (Method::DELETE, None),
            _ => (Method::PATCH, Some(json!({ "proxied": true }))),
        };
        self.api
            .send(method, &path, &[], body.as_ref())
            .await
            .map(drop)
    }
}

#[async_trait]
impl CloudflareAdapter for LiveCloudflareAdapter {
    async fn plan_sync(&self, snapshot: &StateSnapshot) -> Result<CloudflarePlan, AdapterError> {
        let (remote, _) = self.remote(snapshot).await?;
        Ok(plan(&self.desired(snapshot), &remote))
    }

    async fn sync_from_state(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<CloudflarePlan, AdapterError> {
        let _guard = self.syncing.lock().await;
        let (remote, zone_ids) = self.remote(snapshot).await?;
        let desired = self.desired(snapshot);
        let plan = plan(&desired, &remote);
        let mut sync = Sync {
            api: self,
            desired: &desired,
            apps: available_apps(&desired, &remote, &mut Vec::new()),
            zone_ids: &zone_ids,
            group_ids: remote
                .access_groups
                .iter()
                .rev()
                .map(|group| (group.name.clone(), group.id.clone()))
                .collect(),
        };
        // Stops at the first error. Going on could expose a hostname whose
        // Access app was just refused.
        for (done, change) in plan.changes.iter().enumerate() {
            sync.apply(change).await.map_err(|error| {
                failed(format!(
                    "{change} failed after {done} of {} changes: {error}",
                    plan.changes.len()
                ))
            })?;
            tracing::info!("Cloudflare: {change}");
        }
        for blocked in &plan.blocked {
            tracing::warn!(
                "Cloudflare: {} is blocked: {}",
                blocked.name,
                blocked.reason
            );
        }
        Ok(plan)
    }

    async fn preview_seat_reclamation(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<Vec<SeatRevocation>, AdapterError> {
        Ok(plan_seat_reclamation(snapshot, &self.seats().await?, now()))
    }

    async fn reclaim_seats(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<Vec<SeatRevocation>, AdapterError> {
        let revocations = self.preview_seat_reclamation(snapshot).await?;
        if !revocations.is_empty() {
            let body: Value = revocations
                .iter()
                .map(|seat| {
                    json!({
                        "seat_uid": seat.seat_uid,
                        "access_seat": false,
                        "gateway_seat": false,
                    })
                })
                .collect();
            self.send(Method::PATCH, &self.account("seats"), &[], Some(&body))
                .await?;
        }
        Ok(revocations)
    }
}
