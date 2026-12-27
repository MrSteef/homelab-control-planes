//! The live adapter against a small imitation of the Cloudflare API.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a panic is how a test fails; clippy.toml only covers #[test] functions, not their helpers"
)]

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex},
};

use homelab_adapters::cloudflare::*;
use homelab_state_core::{HomelabState, StateSnapshot};
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers::any};

const TUNNEL: &str = "3f2b8c1e-5d47-4a96-8e0b-7c9d1f6a2b34.cfargotunnel.com";
const GROUPS: &str = "accounts/acc/access/groups";
const APPS: &str = "accounts/acc/access/apps";
const USERS: &str = "accounts/acc/access/users";
const DNS: &str = "zones/family.com-id/dns_records";

fn snapshot(edit: impl FnOnce(&mut HomelabState)) -> StateSnapshot {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/valid");
    let mut state = HomelabState::load(&root).unwrap();
    edit(&mut state);
    state.validate().unwrap();
    StateSnapshot::new(state).unwrap()
}

#[derive(Default)]
struct Account {
    /// Collection path to its items, each with an `id`.
    collections: BTreeMap<String, Vec<Value>>,
    /// Method, path and body of everything but `GET`.
    writes: Vec<(String, String, Value)>,
    next_id: u32,
    page_size: usize,
    /// Answer writes to this path with an error.
    refuse: Option<&'static str>,
    /// Replaces a DNS record as soon as the records have been listed.
    change_after_listing: Option<Value>,
}

#[derive(Clone)]
struct FakeCloudflare(Arc<Mutex<Account>>);

impl Account {
    fn answer(&mut self, request: &Request) -> ResponseTemplate {
        let path = request.url.path().trim_start_matches('/').to_owned();
        let query: BTreeMap<String, String> = request.url.query_pairs().into_owned().collect();
        let ok = |result: Value| {
            ResponseTemplate::new(200).set_body_json(json!({ "success": true, "result": result }))
        };
        let method = request.method.as_str();
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        if method != "GET" {
            self.writes
                .push((method.to_owned(), path.clone(), body.clone()));
            if self.refuse.is_some_and(|refused| path.starts_with(refused)) {
                return ResponseTemplate::new(400).set_body_json(json!({
                    "success": false,
                    "errors": [{ "code": 12130, "message": "access.api.error.invalid_request" }],
                    "result": null,
                }));
            }
        }
        if path == "zones" {
            assert_eq!(query["account.id"], "acc");
            let known = ["family.com", "me.com", "stefanveltmaat.com"];
            let name = query["name"].as_str();
            let missing = self.collections.contains_key(&format!("missing {name}"));
            return ok(if known.contains(&name) && !missing {
                json!([{ "id": format!("{name}-id"), "name": name }])
            } else {
                json!([])
            });
        }
        if path.ends_with("/access/seats") {
            return ok(body);
        }
        if ["groups", "apps", "users", "dns_records"].contains(&path.rsplit('/').next().unwrap()) {
            let items = self.collections.entry(path.clone()).or_default();
            if method == "POST" {
                self.next_id = self.next_id.saturating_add(1);
                let mut item = body;
                item["id"] = json!(format!("new-{}", self.next_id));
                items.push(item.clone());
                return ok(item);
            }
            let page: usize = query["page"].parse().unwrap();
            let listed: Vec<_> = items
                .iter()
                .skip(page.saturating_sub(1).saturating_mul(self.page_size))
                .take(self.page_size)
                .cloned()
                .collect();
            if let Some(changed) = self.change_after_listing.take_if(|_| path == DNS) {
                let id = changed["id"].clone();
                *items.iter_mut().find(|item| item["id"] == id).unwrap() = changed;
            }
            return ResponseTemplate::new(200).set_body_json(json!({
                "success": true,
                "result": listed,
                "result_info": { "page": page, "per_page": self.page_size },
            }));
        }

        let (collection, id) = path.rsplit_once('/').unwrap();
        let items = self.collections.get_mut(collection).unwrap();
        let index = items.iter().position(|item| item["id"] == id).unwrap();
        match method {
            "DELETE" => _ = items.remove(index),
            "PUT" => {
                items[index] = body;
                items[index]["id"] = json!(id);
            }
            "PATCH" => {
                for (key, value) in body.as_object().unwrap() {
                    items[index][key] = value.clone();
                }
            }
            _ => return ok(items[index].clone()),
        }
        ok(json!({ "id": id, "name": "saved" }))
    }
}

impl Respond for FakeCloudflare {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        assert_eq!(request.headers["authorization"], "Bearer token");
        self.0.lock().unwrap().answer(request)
    }
}

struct Harness {
    account: Arc<Mutex<Account>>,
    adapter: LiveCloudflareAdapter,
    _server: MockServer,
}

impl Harness {
    async fn new(items: &[(&str, Value)]) -> Self {
        Self::with_idps(items, "").await
    }

    async fn with_idps(items: &[(&str, Value)], allowed_idps: &str) -> Self {
        let mut account = Account {
            // Small, so that every listing needs several pages.
            page_size: 3,
            ..Account::default()
        };
        for (collection, item) in items {
            account
                .collections
                .entry((*collection).to_owned())
                .or_default()
                .push(item.clone());
        }
        let account = Arc::new(Mutex::new(account));
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(FakeCloudflare(account.clone()))
            .mount(&server)
            .await;
        let mut config = LiveConfig::from_lookup(|name| {
            Some(match name {
                "CLOUDFLARE_API_TOKEN" => "token".into(),
                "CLOUDFLARE_ACCOUNT_ID" => "acc".into(),
                "CF_ACCESS_ALLOWED_IDPS" => allowed_idps.into(),
                _ => return None,
            })
        })
        .unwrap();
        config.api_url = server.uri();
        Self {
            account,
            adapter: LiveCloudflareAdapter::new(config),
            _server: server,
        }
    }

    /// Everything as a first sync of the fixtures leaves it.
    async fn synced() -> Self {
        let harness = Self::new(&[]).await;
        harness
            .adapter
            .sync_from_state(&snapshot(|_| {}))
            .await
            .unwrap();
        harness.account.lock().unwrap().writes.clear();
        harness
    }

    fn items(&self, collection: &str) -> Vec<Value> {
        let account = self.account.lock().unwrap();
        account
            .collections
            .get(collection)
            .cloned()
            .unwrap_or_default()
    }

    fn named(&self, collection: &str, name: &str) -> Value {
        self.items(collection)
            .into_iter()
            .find(|item| item["name"] == name)
            .unwrap_or_else(|| panic!("no {name}"))
    }

    fn add(&self, collection: &str, item: Value) {
        let mut account = self.account.lock().unwrap();
        account
            .collections
            .entry(collection.to_owned())
            .or_default()
            .push(item);
    }

    /// `METHOD path` of every write since the last call.
    fn writes(&self) -> Vec<String> {
        std::mem::take(&mut self.account.lock().unwrap().writes)
            .into_iter()
            .map(|(method, path, _)| format!("{method} {path}"))
            .collect()
    }
}

fn dns(id: &str, name: &str, record_type: &str, content: &str) -> Value {
    json!({ "id": id, "name": name, "type": record_type, "content": content, "proxied": true })
}

fn emails(group: &Value) -> Vec<&str> {
    let include = group["include"].as_array().unwrap();
    include
        .iter()
        .map(|rule| rule["email"]["email"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn first_sync_creates_everything_and_the_second_does_nothing() {
    let harness = Harness::new(&[]).await;
    let snapshot = snapshot(|_| {});
    let preview = harness.adapter.plan_sync(&snapshot).await.unwrap();
    assert!(harness.writes().is_empty(), "a preview changes nothing");
    let applied = harness.adapter.sync_from_state(&snapshot).await.unwrap();
    assert_eq!(applied, preview);
    assert_eq!(harness.writes().len(), preview.changes.len());

    // `code` is for whoever has `features.code`, admin or not.
    let group = harness.named(GROUPS, "homelab: feature code");
    assert_eq!(emails(&group), ["brother@family.com", "stefan@family.com"]);
    let app = harness.named(APPS, "homelab: code");
    assert_eq!(app["type"], "self_hosted");
    assert_eq!(app["domain"], "code.family.com");
    assert_eq!(app["policies"].as_array().unwrap().len(), 1);
    assert_eq!(app["policies"][0]["decision"], "allow");
    assert_eq!(
        app["policies"][0]["include"],
        json!([{ "group": { "id": group["id"] } }])
    );
    assert!(app.get("allowed_idps").is_none());

    // The admin pages of a public blog, on both of its paths.
    let app = harness.named(APPS, "homelab: moms-garden-blog production wp-admin");
    assert_eq!(
        app["destinations"],
        json!([
            { "type": "public", "uri": "garden.family.com/wp-admin*" },
            { "type": "public", "uri": "garden.family.com/wp-login.php" },
        ])
    );
    let admins = harness.named(GROUPS, "homelab: admins");
    assert_eq!(
        app["policies"][0]["include"],
        json!([
            { "group": { "id": admins["id"] } },
            { "email": { "email": "mom@family.com" } },
        ])
    );

    let record = harness.named(DNS, "code.family.com");
    assert_eq!(record["type"], "CNAME");
    assert_eq!(record["content"], TUNNEL);
    assert_eq!(record["proxied"], true);
    let me_com = harness.items("zones/me.com-id/dns_records");
    assert_eq!(me_com.len(), 3, "each hostname goes to its own zone");

    let again = harness.adapter.sync_from_state(&snapshot).await.unwrap();
    assert_eq!(again, CloudflarePlan::default());
    assert_eq!(harness.writes(), Vec::<String>::new());
}

#[tokio::test]
async fn revoking_code_updates_only_its_group() {
    let harness = Harness::synced().await;
    let without_brother = snapshot(|state| {
        let brother = state.access.users.get_mut("brother").unwrap();
        brother.features.code = false;
    });
    harness
        .adapter
        .sync_from_state(&without_brother)
        .await
        .unwrap();
    let group = harness.named(GROUPS, "homelab: feature code");
    assert_eq!(emails(&group), ["stefan@family.com"]);
    assert_eq!(harness.writes().len(), 1);

    // With nobody left, the app stays and denies everyone.
    let without_anyone = snapshot(|state| {
        for user in state.access.users.values_mut() {
            user.features.code = false;
        }
    });
    harness
        .adapter
        .sync_from_state(&without_anyone)
        .await
        .unwrap();
    let app = harness.named(APPS, "homelab: code");
    assert_eq!(app["policies"], json!([]));
    let groups = harness.items(GROUPS);
    assert!(groups.iter().all(|g| g["name"] != "homelab: feature code"));
}

/// An app as created by hand in the dashboard before the first sync.
fn handmade_settings_app() -> Value {
    json!({
        "id": "settings-app",
        "aud": "audience-tag",
        "name": "homelab: settings",
        "type": "self_hosted",
        "domain": "settings.family.com",
        "self_hosted_domains": ["settings.family.com"],
        "destinations": [{ "type": "public", "uri": "settings.family.com" }],
        "allowed_idps": ["one-time-pin"],
        "session_duration": "24h",
        "policies": [
            { "id": "p1", "decision": "bypass", "include": [{ "everyone": {} }] },
        ],
    })
}

#[tokio::test]
async fn an_existing_app_is_corrected_but_keeps_its_other_settings() {
    let harness = Harness::new(&[(APPS, handmade_settings_app())]).await;
    harness
        .adapter
        .sync_from_state(&snapshot(|_| {}))
        .await
        .unwrap();
    let app = harness.named(APPS, "homelab: settings");
    assert_eq!(app["id"], "settings-app", "updated in place");
    assert_eq!(app["allowed_idps"], json!(["one-time-pin"]));
    assert_eq!(app["session_duration"], "24h");
    assert_eq!(app["policies"].as_array().unwrap().len(), 1);
    assert_eq!(app["policies"][0]["decision"], "allow");
    assert_eq!(app["destinations"].as_array().unwrap().len(), 2);
    assert!(app.get("aud").is_none(), "read-only fields are not sent");
}

#[tokio::test]
async fn identity_providers_are_only_set_when_configured() {
    let app = [(APPS, handmade_settings_app())];
    let harness = Harness::with_idps(&app, "pocket-id, one-time-pin").await;
    let snapshot = snapshot(|_| {});
    harness.adapter.sync_from_state(&snapshot).await.unwrap();
    for app in harness.items(APPS) {
        assert_eq!(app["allowed_idps"], json!(["one-time-pin", "pocket-id"]));
    }
    let again = harness.adapter.plan_sync(&snapshot).await.unwrap();
    assert_eq!(again, CloudflarePlan::default());
}

#[tokio::test]
async fn unexposing_a_project_removes_its_hostname_before_its_protection() {
    let harness = Harness::synced().await;
    let removed = snapshot(|state| {
        state.projects.projects.remove("mail-guard");
    });
    harness.adapter.sync_from_state(&removed).await.unwrap();
    let writes = harness.writes();
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert!(writes[0].starts_with("DELETE zones/stefanveltmaat.com-id/dns_records/"));
    assert!(writes[1].starts_with(&format!("DELETE {APPS}/")));
    assert_eq!(
        harness.items("zones/stefanveltmaat.com-id/dns_records"),
        Vec::<Value>::new()
    );
}

#[tokio::test]
async fn records_that_do_not_point_to_our_tunnel_are_never_written() {
    let foreign = [
        dns("mx", "family.com", "MX", "mail.protonmail.ch"),
        dns(
            "spf",
            "family.com",
            "TXT",
            "v=spf1 include:_spf.protonmail.ch ~all",
        ),
        dns(
            "dkim",
            "protonmail._domainkey.family.com",
            "CNAME",
            "protonmail.domainkey.example",
        ),
        dns("txt", "old.family.com", "TXT", TUNNEL),
        dns("a", "home.family.com", "A", "203.0.113.9"),
        dns(
            "other",
            "lab.family.com",
            "CNAME",
            "another-tunnel.cfargotunnel.com",
        ),
        // Takes a hostname that we want.
        dns("taken", "photos.family.com", "CNAME", "photos.example.com"),
    ];
    let harness = Harness::new(&[]).await;
    for record in &foreign {
        harness.add(DNS, record.clone());
    }
    // Ours, but no longer wanted. Cloudflare may report another case.
    harness.add(
        DNS,
        dns("stale", "Stale.family.com", "CNAME", &TUNNEL.to_uppercase()),
    );
    // Ours and wanted, but its proxy was switched off.
    let mut unproxied = dns("unproxied", "nas.family.com", "CNAME", TUNNEL);
    unproxied["proxied"] = json!(false);
    harness.add(DNS, unproxied);

    let plan = harness
        .adapter
        .sync_from_state(&snapshot(|_| {}))
        .await
        .unwrap();
    let after = harness.items(DNS);
    for record in &foreign {
        assert!(after.contains(record), "{record}");
    }
    assert!(after.iter().all(|r| r["id"] != "stale"));
    assert_eq!(harness.named(DNS, "nas.family.com")["proxied"], true);
    let touched: Vec<_> = harness
        .writes()
        .into_iter()
        .filter(|write| write.contains(DNS) && !write.starts_with("POST"))
        .collect();
    assert_eq!(
        touched,
        [
            format!("PATCH {DNS}/unproxied"),
            format!("DELETE {DNS}/stale")
        ]
    );
    let blocked: Vec<_> = plan.blocked.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(blocked, ["photos.family.com"]);
}

#[tokio::test]
async fn a_record_that_changes_after_it_was_listed_is_left_alone() {
    let harness = Harness::synced().await;
    harness.add(DNS, dns("stale", "stale.family.com", "CNAME", TUNNEL));
    let repointed = dns(
        "stale",
        "stale.family.com",
        "CNAME",
        "elsewhere.example.com",
    );
    {
        let mut account = harness.account.lock().unwrap();
        // One page, so that the change lands after all records were read.
        account.page_size = 1000;
        account.change_after_listing = Some(repointed.clone());
    }
    let error = harness
        .adapter
        .sync_from_state(&snapshot(|_| {}))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("refusing to change"), "{error}");
    assert!(harness.items(DNS).contains(&repointed));
    assert_eq!(harness.writes(), Vec::<String>::new());
}

#[tokio::test]
async fn other_access_groups_and_apps_are_left_alone() {
    let app = json!({
        "id": "mine", "name": "My NAS", "type": "self_hosted", "domain": "nas.family.com",
        "policies": [{ "decision": "allow", "include": [{ "everyone": {} }] }],
    });
    let group = json!({ "id": "friends", "name": "Friends", "include": [{ "everyone": {} }] });
    let harness = Harness::new(&[(APPS, app.clone()), (GROUPS, group.clone())]).await;
    let plan = harness
        .adapter
        .sync_from_state(&snapshot(|_| {}))
        .await
        .unwrap();
    assert!(harness.items(APPS).contains(&app));
    assert!(harness.items(GROUPS).contains(&group));
    assert_eq!(plan.blocked.len(), 1);
    assert_eq!(plan.blocked[0].name, "nas.family.com");
    assert!(plan.blocked[0].reason.contains("My NAS"));
}

#[tokio::test]
async fn an_error_stops_the_sync_before_unprotected_hostnames_appear() {
    let harness = Harness::new(&[]).await;
    harness.account.lock().unwrap().refuse = Some(APPS);
    let snapshot = snapshot(|_| {});
    let error = harness
        .adapter
        .sync_from_state(&snapshot)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("invalid_request (12130)"), "{error}");
    assert!(!error.contains("token"), "{error}");
    assert_eq!(harness.items(DNS), Vec::<Value>::new());

    // The next sync picks up where this one stopped.
    harness.account.lock().unwrap().refuse = None;
    harness.adapter.sync_from_state(&snapshot).await.unwrap();
    let plan = harness.adapter.plan_sync(&snapshot).await.unwrap();
    assert_eq!(plan, CloudflarePlan::default());
}

#[tokio::test]
async fn a_zone_outside_the_account_blocks_only_its_own_hostnames() {
    let harness = Harness::new(&[("missing me.com", json!({}))]).await;
    let plan = harness
        .adapter
        .sync_from_state(&snapshot(|_| {}))
        .await
        .unwrap();
    let blocked: Vec<_> = plan.blocked.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(
        blocked,
        ["ai.me.com", "dashboard.me.com", "settings.me.com"]
    );
    let app = harness.named(APPS, "homelab: settings");
    assert_eq!(app["destinations"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn seats_are_previewed_and_revoked() {
    let seat = |email: &str, login: Value, gateway: bool| {
        json!({
            "id": email, "email": email, "seat_uid": format!("seat-{email}"),
            "access_seat": true, "gateway_seat": gateway, "last_successful_login": login,
        })
    };
    let long_ago = json!("2020-01-01T00:00:00Z");
    let recently = json!(
        chrono::DateTime::from_timestamp(
            i64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs()
            )
            .unwrap(),
            0
        )
        .unwrap()
        .to_rfc3339()
    );
    let mut without_seat = seat("former@example.com", long_ago.clone(), false);
    without_seat["access_seat"] = json!(false);
    let harness = Harness::new(&[
        (USERS, seat("stefan@family.com", recently.clone(), false)),
        (USERS, seat("mom@family.com", long_ago.clone(), false)),
        // Still connected through WARP.
        (USERS, seat("brother@family.com", long_ago, true)),
        (USERS, seat("grandpa@family.com", recently.clone(), false)),
        (USERS, seat("stranger@example.com", recently, false)),
        (USERS, without_seat),
    ])
    .await;
    let snapshot = snapshot(|_| {});
    let preview = harness
        .adapter
        .preview_seat_reclamation(&snapshot)
        .await
        .unwrap();
    let found: Vec<_> = preview
        .iter()
        .map(|seat| (seat.email.as_str(), seat.reason))
        .collect();
    assert_eq!(
        found,
        [
            ("mom@family.com", SeatRevocationReason::Inactive),
            ("grandpa@family.com", SeatRevocationReason::NoEnabledUser),
            ("stranger@example.com", SeatRevocationReason::NoEnabledUser),
        ]
    );
    assert_eq!(harness.writes(), Vec::<String>::new());

    let revoked = harness.adapter.reclaim_seats(&snapshot).await.unwrap();
    assert_eq!(revoked, preview);
    let (method, path, body) = harness.account.lock().unwrap().writes[0].clone();
    assert_eq!(
        (method.as_str(), path.as_str()),
        ("PATCH", "accounts/acc/access/seats")
    );
    assert_eq!(body.as_array().unwrap().len(), 3);
    assert_eq!(
        body[0],
        json!({ "seat_uid": "seat-mom@family.com", "access_seat": false, "gateway_seat": false })
    );
}

#[test]
fn live_needs_credentials() {
    let live = |token: &'static str| {
        from_lookup(move |name| match name {
            "ADAPTER_CLOUDFLARE" => Some("live".into()),
            "CLOUDFLARE_API_TOKEN" => Some(token.into()),
            "CLOUDFLARE_ACCOUNT_ID" => Some("acc".into()),
            _ => None,
        })
    };
    assert!(live("token").is_ok());
    let error = live("").err().unwrap().to_string();
    assert!(error.contains("CLOUDFLARE_API_TOKEN"), "{error}");
    assert!(from_lookup(|_| None).is_err(), "no silent default");
}
