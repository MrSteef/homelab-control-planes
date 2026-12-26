use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{DomainSet, Id};

/// `data/projects.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectsFile {
    pub schema_version: u32,
    pub projects: BTreeMap<Id, Project>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub display_name: String,
    pub description: String,
    pub owner: Id,
    #[serde(flatten)]
    pub kind: ProjectKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
// Projects are few and short-lived in memory; boxing would only obscure the
// shape documented in SCHEMAS.md.
#[allow(clippy::large_enum_variant)]
pub enum ProjectKind {
    GitApp {
        repo: RepoConfig,
        staging: GitEnvironment,
        production: GitEnvironment,
        ecosystem_roles: Vec<Id>,
        internal_bindings: InternalBindings,
    },
    /// Tagged `"wordpress"` as in the documented JSON; plain `snake_case`
    /// would produce `"word_press"`.
    #[serde(rename = "wordpress")]
    WordPress {
        php_version: String,
        staging: WpEnvironment,
        production: WpEnvironment,
        protect_wp_admin: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RepoConfig {
    ForgejoPrimary {
        repo: String,
        github_push_mirror: Option<GithubMirror>,
    },
    GithubPrimary {
        repo: String,
        github: GithubMirror,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubMirror {
    pub owner: String,
    pub repo: String,
    pub visibility: RepoVisibility,
    pub branches: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoVisibility {
    Public,
    Private,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InternalBindings {
    pub mail_service: Option<Id>,
    pub llm_access: bool,
    pub persistent_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum GitEnvironment {
    Initial,
    Disabled {
        branch: String,
        domains: DomainSet,
        exposure: Exposure,
    },
    Enabled {
        branch: String,
        domains: DomainSet,
        exposure: Exposure,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum WpEnvironment {
    Initial,
    Disabled {
        domains: DomainSet,
        exposure: Exposure,
    },
    Enabled {
        domains: DomainSet,
        exposure: Exposure,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Exposure {
    InternalOnly {
        allowed_groups: Vec<Id>,
        allowed_users: Vec<Id>,
    },
    CloudflareProtected {
        allowed_groups: Vec<Id>,
        allowed_users: Vec<Id>,
    },
    CloudflarePublic,
}

impl Exposure {
    pub fn is_cloudflare(&self) -> bool {
        !matches!(self, Self::InternalOnly { .. })
    }

    /// `(allowed_groups, allowed_users)`, both empty for public exposure.
    pub fn allowed(&self) -> (&[Id], &[Id]) {
        match self {
            Self::InternalOnly {
                allowed_groups,
                allowed_users,
            }
            | Self::CloudflareProtected {
                allowed_groups,
                allowed_users,
            } => (allowed_groups, allowed_users),
            Self::CloudflarePublic => (&[], &[]),
        }
    }
}

/// `"staging"` or `"production"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentName {
    Staging,
    Production,
}

impl EnvironmentName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Staging => "staging",
            Self::Production => "production",
        }
    }
}

/// Kind-independent view of a configured (`Disabled` or `Enabled`) environment.
#[derive(Debug, Clone, Copy)]
pub struct ConfiguredEnvironment<'a> {
    pub name: EnvironmentName,
    pub enabled: bool,
    pub domains: &'a DomainSet,
    pub exposure: &'a Exposure,
}

impl Project {
    /// The environments that hold domains; `Initial` ones are skipped.
    pub fn configured_environments(&self) -> Vec<ConfiguredEnvironment<'_>> {
        use EnvironmentName::{Production, Staging};
        let views = match &self.kind {
            ProjectKind::GitApp {
                staging,
                production,
                ..
            } => [staging.view(Staging), production.view(Production)],
            ProjectKind::WordPress {
                staging,
                production,
                ..
            } => [staging.view(Staging), production.view(Production)],
        };
        views.into_iter().flatten().collect()
    }
}

impl GitEnvironment {
    fn view(&self, name: EnvironmentName) -> Option<ConfiguredEnvironment<'_>> {
        let (domains, exposure) = match self {
            Self::Initial => return None,
            Self::Disabled {
                domains, exposure, ..
            }
            | Self::Enabled {
                domains, exposure, ..
            } => (domains, exposure),
        };
        Some(ConfiguredEnvironment {
            name,
            enabled: matches!(self, Self::Enabled { .. }),
            domains,
            exposure,
        })
    }
}

impl WpEnvironment {
    fn view(&self, name: EnvironmentName) -> Option<ConfiguredEnvironment<'_>> {
        let (domains, exposure) = match self {
            Self::Initial => return None,
            Self::Disabled { domains, exposure } | Self::Enabled { domains, exposure } => {
                (domains, exposure)
            }
        };
        Some(ConfiguredEnvironment {
            name,
            enabled: matches!(self, Self::Enabled { .. }),
            domains,
            exposure,
        })
    }
}
