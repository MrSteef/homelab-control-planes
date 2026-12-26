use std::{collections::BTreeMap, fmt, net::Ipv4Addr};

use serde::{Deserialize, Serialize};

use super::{DomainSet, Id};

/// `data/system.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemFile {
    pub schema_version: u32,
    pub domains: Domains,
    pub auth: AuthConfig,
    pub devices: BTreeMap<Id, Device>,
    pub maintenance: Maintenance,
}

impl SystemFile {
    #[must_use]
    pub fn service(&self, service: CoreService) -> Option<&DomainSet> {
        self.domains.services.get(&service)
    }

    /// `https://<domains.services.identity.canonical>`
    #[must_use]
    pub fn oidc_issuer(&self) -> Option<String> {
        self.service(CoreService::Identity)
            .map(|domains| format!("https://{}", domains.canonical))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Domains {
    pub zones: DomainSet,
    /// Validation requires every [`CoreService`] to be present.
    pub services: BTreeMap<CoreService, DomainSet>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreService {
    Settings,
    AppStore,
    Ai,
    Nas,
    Photos,
    Desktop,
    Code,
    Identity,
    Git,
    Projects,
    Vault,
    Ntfy,
}

impl CoreService {
    pub const ALL: [Self; 12] = [
        Self::Settings,
        Self::AppStore,
        Self::Ai,
        Self::Nas,
        Self::Photos,
        Self::Desktop,
        Self::Code,
        Self::Identity,
        Self::Git,
        Self::Projects,
        Self::Vault,
        Self::Ntfy,
    ];

    /// `git`, `vault` and `ntfy` are never exposed through Cloudflare.
    #[must_use]
    pub const fn is_internal_only(self) -> bool {
        matches!(self, Self::Git | Self::Vault | Self::Ntfy)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::AppStore => "app_store",
            Self::Ai => "ai",
            Self::Nas => "nas",
            Self::Photos => "photos",
            Self::Desktop => "desktop",
            Self::Code => "code",
            Self::Identity => "identity",
            Self::Git => "git",
            Self::Projects => "projects",
            Self::Vault => "vault",
            Self::Ntfy => "ntfy",
        }
    }
}

impl fmt::Display for CoreService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    pub cloudflare_team_domain: String,
    pub cloudflare_tunnel_id: String,
    pub inactive_seat_reclaim_days: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub display_name: String,
    pub tailscale_hostname: String,
    #[serde(flatten)]
    pub role: DeviceRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum DeviceRole {
    Server { lan_ip: Ipv4Addr },
    Workstation { lan_ip: Option<Ipv4Addr> },
    Chromebook,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Maintenance {
    pub vault_zip_max_age_days: u32,
    pub ai_idle_index_delay_seconds: u32,
    pub nix_gc_older_than_days: u32,
    /// `null` keeps history forever; an absent key means the default of 365.
    #[serde(default = "default_presence_retention")]
    pub presence_history_retention_days: Option<u32>,
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "serde needs the type of the field"
)]
const fn default_presence_retention() -> Option<u32> {
    Some(365)
}
