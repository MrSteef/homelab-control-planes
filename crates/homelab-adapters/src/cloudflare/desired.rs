//! What Cloudflare should have for one state snapshot.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use homelab_state_core::{
    StateSnapshot,
    model::{
        AccessFile, ConfiguredEnvironment, CoreService, DomainSet, Exposure, Id, Project,
        ProjectKind, User,
    },
};

/// Starts the name of every Access group and app that this adapter owns.
pub const MANAGED_PREFIX: &str = "homelab: ";

/// What an Access application protects: a host, or one path pattern on it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccessTarget {
    pub hostname: String,
    pub path: Option<String>,
}

impl AccessTarget {
    fn new(hostname: &str, path: Option<&str>) -> Self {
        Self {
            hostname: hostname.to_owned(),
            path: path.map(str::to_owned),
        }
    }
}

impl fmt::Display for AccessTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hostname)?;
        f.write_str(self.path.as_deref().unwrap_or(""))
    }
}

/// One way to be let in; matching any rule of an app is enough.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccessRule {
    /// Members of the Access group with this name.
    Group(String),
    Email(String),
    /// Anything this adapter never writes, as found at Cloudflare.
    Other(String),
}

impl fmt::Display for AccessRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Group(name) => write!(f, "group \"{name}\""),
            Self::Email(email) => f.write_str(email),
            Self::Other(rule) => write!(f, "rule {rule}"),
        }
    }
}

/// An Access application with its single allow policy.
///
/// All hostnames of a service share one application, because its audience tag
/// (`CF_ACCESS_AUD`) has to be the same on every one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessApp {
    /// The canonical host comes first. Never empty.
    pub destinations: Vec<AccessTarget>,
    /// Empty means that nobody gets in.
    pub rules: BTreeSet<AccessRule>,
}

/// Everything Cloudflare should have for one state snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredState {
    /// Name to member emails. Never empty: Cloudflare has no empty groups.
    pub access_groups: BTreeMap<String, BTreeSet<String>>,
    pub access_apps: BTreeMap<String, AccessApp>,
    /// Hostname to the zone it belongs to.
    pub hostnames: BTreeMap<String, String>,
    /// `<cloudflare_tunnel_id>.cfargotunnel.com`
    pub tunnel_target: String,
    /// `None` leaves the identity providers of every app as they are.
    pub allowed_idps: Option<BTreeSet<String>>,
}

/// Sets of users that become Access groups.
#[derive(Clone, Copy)]
enum Audience<'a> {
    Everyone,
    Admins,
    Feature(&'static str, fn(&User) -> bool),
    Group(&'a Id),
}

impl Audience<'_> {
    fn name(self) -> String {
        match self {
            Self::Everyone => format!("{MANAGED_PREFIX}everyone"),
            Self::Admins => format!("{MANAGED_PREFIX}admins"),
            Self::Feature(name, _) => format!("{MANAGED_PREFIX}feature {name}"),
            Self::Group(id) => format!("{MANAGED_PREFIX}group {id}"),
        }
    }

    /// Emails of its enabled users.
    fn members(self, access: &AccessFile) -> BTreeSet<String> {
        let includes = |user: &User| match self {
            Self::Everyone => true,
            Self::Admins => user.is_active_admin(),
            Self::Feature(_, has) => has(user),
            Self::Group(id) => user.groups.contains(id),
        };
        access
            .users
            .values()
            .filter(|user| user.enabled && includes(user))
            .map(|user| user.email.clone())
            .collect()
    }
}

const WEB_DESKTOP: Audience<'_> = Audience::Feature("web_desktop", |u| u.features.web_desktop);
const CHROMEBOOK: Audience<'_> = Audience::Feature("chromebook", |u| u.features.chromebook);
const AI_CHAT: Audience<'_> = Audience::Feature("ai_chat", |u| u.features.ai_chat);
const NAS: Audience<'_> = Audience::Feature("nas", |u| u.features.nas);
const PHOTOS: Audience<'_> = Audience::Feature("photos", |u| u.features.photos);
const CODE: Audience<'_> = Audience::Feature("code", |u| u.features.code);
const PROJECTS: Audience<'_> = Audience::Feature("projects", |u| u.features.projects);

/// Who may open a core service through Cloudflare. `None` for services without
/// an Access application.
const fn service_audience(service: CoreService) -> Option<&'static [Audience<'static>]> {
    Some(match service {
        CoreService::Settings => &[Audience::Everyone],
        CoreService::AppStore => &[WEB_DESKTOP, CHROMEBOOK, Audience::Admins],
        CoreService::Ai => &[AI_CHAT],
        CoreService::Nas => &[NAS],
        CoreService::Photos => &[PHOTOS],
        CoreService::Desktop => &[WEB_DESKTOP],
        CoreService::Code => &[CODE],
        CoreService::Projects => &[PROJECTS, Audience::Admins],
        // Pocket ID is what users log in *with*. Putting Access in front of it
        // would lock everyone out. The others are internal-only.
        CoreService::Identity | CoreService::Git | CoreService::Vault | CoreService::Ntfy => {
            return None;
        }
    })
}

impl DesiredState {
    #[must_use]
    pub fn from_snapshot(snapshot: &StateSnapshot) -> Self {
        let state = &snapshot.state;
        let mut builder = Builder {
            access: &state.access,
            zones: &state.system.domains.zones,
            desired: Self {
                access_groups: BTreeMap::new(),
                access_apps: BTreeMap::new(),
                hostnames: BTreeMap::new(),
                tunnel_target: format!(
                    "{}.cfargotunnel.com",
                    state.system.auth.cloudflare_tunnel_id
                ),
                allowed_idps: None,
            },
        };
        for (service, domains) in &state.system.domains.services {
            if service.is_internal_only() {
                continue;
            }
            builder.expose(domains);
            if let Some(audiences) = service_audience(*service) {
                let rules = builder.rules(audiences, &[]);
                builder.protect(service.as_str(), domains, &[None], rules);
            }
        }
        for (id, project) in &state.projects.projects {
            for env in project.configured_environments() {
                if env.enabled && env.exposure.is_cloudflare() {
                    builder.project_environment(id, project, env);
                }
            }
        }
        builder.desired
    }
}

struct Builder<'a> {
    access: &'a AccessFile,
    zones: &'a DomainSet,
    desired: DesiredState,
}

impl Builder<'_> {
    fn project_environment(&mut self, id: &Id, project: &Project, env: ConfiguredEnvironment<'_>) {
        let name = format!("{id} {}", env.name.as_str());
        self.expose(env.domains);
        if let Exposure::CloudflareProtected {
            allowed_groups,
            allowed_users,
        } = env.exposure
        {
            let groups: Vec<_> = allowed_groups.iter().map(Audience::Group).collect();
            let rules = self.rules(&groups, allowed_users);
            self.protect(&name, env.domains, &[None], rules);
        }
        if let ProjectKind::WordPress {
            protect_wp_admin: true,
            ..
        } = project.kind
        {
            let rules = self.rules(&[Audience::Admins], std::slice::from_ref(&project.owner));
            let paths = [Some("/wp-admin*"), Some("/wp-login.php")];
            self.protect(&format!("{name} wp-admin"), env.domains, &paths, rules);
        }
    }

    fn expose(&mut self, domains: &DomainSet) {
        for host in domains.iter() {
            // Validation guarantees a zone.
            if let Some(zone) = self.zones.zone_for(host) {
                self.desired
                    .hostnames
                    .insert(host.to_owned(), zone.to_owned());
            }
        }
    }

    /// Rules for `audiences`, creating the Access groups they need, plus single
    /// `users`. Disabled users and groups without enabled members are left out.
    fn rules(&mut self, audiences: &[Audience<'_>], users: &[Id]) -> BTreeSet<AccessRule> {
        let mut rules: BTreeSet<_> = users
            .iter()
            .filter_map(|id| self.access.users.get(id))
            .filter(|user| user.enabled)
            .map(|user| AccessRule::Email(user.email.clone()))
            .collect();
        for audience in audiences {
            let members = audience.members(self.access);
            if !members.is_empty() {
                self.desired.access_groups.insert(audience.name(), members);
                rules.insert(AccessRule::Group(audience.name()));
            }
        }
        rules
    }

    fn protect(
        &mut self,
        name: &str,
        domains: &DomainSet,
        paths: &[Option<&str>],
        rules: BTreeSet<AccessRule>,
    ) {
        let destinations = domains
            .iter()
            .flat_map(|host| paths.iter().map(|path| AccessTarget::new(host, *path)))
            .collect();
        self.desired.access_apps.insert(
            format!("{MANAGED_PREFIX}{name}"),
            AccessApp {
                destinations,
                rules,
            },
        );
    }
}
