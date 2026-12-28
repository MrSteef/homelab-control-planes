//! `ADAPTER_*` selectors.
//!
//! There are deliberately no defaults. A production service that silently fell
//! back to a mock would, for example, accept secrets and throw them away.

use std::env;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SelectorError {
    #[error("{variable} is not set (expected {expected})")]
    Missing {
        variable: &'static str,
        expected: &'static str,
    },
    #[error("{variable}={value:?} is not valid (expected {expected})")]
    Invalid {
        variable: &'static str,
        value: String,
        expected: &'static str,
    },
    /// The NixOS parts arrive together with `homelab-core`.
    #[error("{variable}={value} is not available in this version yet (use {instead})")]
    Unavailable {
        variable: &'static str,
        value: &'static str,
        instead: &'static str,
    },
    #[error("the adapter could not be created: {0}")]
    Setup(String),
}

macro_rules! selector {
    ($(#[$doc:meta])* $name:ident, $variable:literal, $expected:literal, { $($variant:ident = $value:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const VARIABLE: &'static str = $variable;

            /// # Errors
            ///
            /// If the variable is missing or has an unknown value.
            pub fn from_env() -> Result<Self, SelectorError> {
                Self::from_lookup(|name| env::var(name).ok())
            }

            /// # Errors
            ///
            /// If the variable is missing or has an unknown value.
            pub fn from_lookup(
                lookup: impl Fn(&str) -> Option<String>,
            ) -> Result<Self, SelectorError> {
                match lookup(Self::VARIABLE).as_deref() {
                    $(Some($value) => Ok(Self::$variant),)+
                    None | Some("") => Err(SelectorError::Missing {
                        variable: Self::VARIABLE,
                        expected: $expected,
                    }),
                    Some(value) => Err(SelectorError::Invalid {
                        variable: Self::VARIABLE,
                        value: value.to_owned(),
                        expected: $expected,
                    }),
                }
            }
        }
    };
}

selector!(CloudflareSelector, "ADAPTER_CLOUDFLARE", "live or dry_run", {
    Live = "live",
    DryRun = "dry_run",
});
selector!(DeploySelector, "ADAPTER_DEPLOY", "mock or nixos", {
    Mock = "mock",
    Nixos = "nixos",
});
selector!(SecretsSelector, "ADAPTER_SECRETS", "dev or sops", {
    Dev = "dev",
    Sops = "sops",
});
selector!(CatalogSelector, "ADAPTER_CATALOG", "static or nixpkgs", {
    Static = "static",
    Nixpkgs = "nixpkgs",
});
selector!(HealthSelector, "ADAPTER_HEALTH", "mock or nixos", {
    Mock = "mock",
    Nixos = "nixos",
});
selector!(ProjectsSelector, "ADAPTER_PROJECTS", "mock or nixos", {
    Mock = "mock",
    Nixos = "nixos",
});

/// All six selectors, for a binary that uses every adapter. Others can parse
/// just the selectors they need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdapterSelection {
    pub cloudflare: CloudflareSelector,
    pub deploy: DeploySelector,
    pub secrets: SecretsSelector,
    pub catalog: CatalogSelector,
    pub health: HealthSelector,
    pub projects: ProjectsSelector,
}

impl AdapterSelection {
    /// # Errors
    ///
    /// If a variable is missing or has an unknown value.
    pub fn from_env() -> Result<Self, SelectorError> {
        Self::from_lookup(|name| env::var(name).ok())
    }

    /// # Errors
    ///
    /// If a variable is missing or has an unknown value.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, SelectorError> {
        Ok(Self {
            cloudflare: CloudflareSelector::from_lookup(&lookup)?,
            deploy: DeploySelector::from_lookup(&lookup)?,
            secrets: SecretsSelector::from_lookup(&lookup)?,
            catalog: CatalogSelector::from_lookup(&lookup)?,
            health: HealthSelector::from_lookup(&lookup)?,
            projects: ProjectsSelector::from_lookup(&lookup)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn select(values: [&str; 6]) -> Result<AdapterSelection, SelectorError> {
        let names = [
            "ADAPTER_CLOUDFLARE",
            "ADAPTER_DEPLOY",
            "ADAPTER_SECRETS",
            "ADAPTER_CATALOG",
            "ADAPTER_HEALTH",
            "ADAPTER_PROJECTS",
        ];
        AdapterSelection::from_lookup(|name| {
            let index = names.iter().position(|known| *known == name)?;
            Some(values[index].to_owned())
        })
    }

    #[test]
    fn every_documented_value_parses() {
        let dev = select(["dry_run", "mock", "dev", "static", "mock", "mock"]).unwrap();
        assert_eq!(dev.cloudflare, CloudflareSelector::DryRun);
        assert_eq!(dev.secrets, SecretsSelector::Dev);
        let production = select(["live", "nixos", "sops", "nixpkgs", "nixos", "nixos"]).unwrap();
        assert_eq!(production.catalog, CatalogSelector::Nixpkgs);
        assert_eq!(production.projects, ProjectsSelector::Nixos);
    }

    #[test]
    fn missing_and_unknown_values_are_errors() {
        assert!(matches!(
            select(["", "mock", "dev", "static", "mock", "mock"]),
            Err(SelectorError::Missing { .. })
        ));
        let error = select(["dry_run", "mock", "sosp", "static", "mock", "mock"]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "ADAPTER_SECRETS=\"sosp\" is not valid (expected dev or sops)"
        );
    }
}
