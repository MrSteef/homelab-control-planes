use std::collections::BTreeMap;

use laravel::config::{self, Env, server::Server};

/// The variables from section 4 of `docs/SPEC.md`. The shared crates check
/// them, each app only the ones that it uses.
const VARIABLES: [&str; 15] = [
    "ADAPTER_CATALOG",
    "ADAPTER_CLOUDFLARE",
    "ADAPTER_DEPLOY",
    "ADAPTER_HEALTH",
    "ADAPTER_PROJECTS",
    "ADAPTER_SECRETS",
    "CF_ACCESS_ALLOWED_IDPS",
    "CF_ACCESS_AUD",
    "CLOUDFLARE_ACCOUNT_ID",
    "CLOUDFLARE_API_TOKEN",
    "GIT_AUTO_PUSH",
    "OIDC_CLIENT_ID",
    "PRESENCE_API_SECRET",
    "PRESENCE_API_URL",
    "STATE_REPO_PATH",
];

pub struct Homelab(BTreeMap<&'static str, String>);

impl Homelab {
    pub(crate) fn from_env(env: &Env) -> Self {
        let variables = VARIABLES
            .into_iter()
            .filter_map(|name| Some((name, env.get(name)?)));
        Self(variables.collect())
    }

    /// The shared crates read their variables by name.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<String> {
        self.0.get(name).cloned()
    }
}

/// Every binary of the homelab listens on `APP_HOST` and `APP_PORT`.
#[config::section]
fn server(env: &Env) -> Server {
    let mut server = Server::from_env(env);
    server.host = env.require("APP_HOST");
    server.port = env.require("APP_PORT");
    server
}
