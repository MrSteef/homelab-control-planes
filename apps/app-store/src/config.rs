use laravel::config::{
    self, Env, Section, app::App, broadcasting::Broadcasting, reverb::Reverb, server::Server,
};

/// The variables from section 4 of `docs/SPEC.md`. The shared crates check
/// them.
#[derive(Clone, Section)]
pub struct Homelab {
    #[env("ADAPTER_CATALOG")]
    adapter_catalog: Option<String>,
    #[env("ADAPTER_DEPLOY")]
    adapter_deploy: Option<String>,
    #[env("CF_ACCESS_AUD")]
    cf_access_aud: Option<String>,
    #[env("GIT_AUTO_PUSH")]
    git_auto_push: Option<String>,
    #[env("OIDC_CLIENT_ID")]
    oidc_client_id: Option<String>,
    #[env("PRESENCE_API_SECRET")]
    presence_api_secret: Option<String>,
    #[env("PRESENCE_API_URL")]
    presence_api_url: Option<String>,
    #[env("STATE_REPO_PATH")]
    state_repo_path: Option<String>,
    /// Where browsers find the WebSocket server. By default at the address of
    /// the page, where the proxy passes `/app/` on to it.
    #[env("WEBSOCKET_URL")]
    pub websocket_url: Option<String>,
}

impl Homelab {
    /// The shared crates read their variables by name.
    pub fn lookup(&self, name: &str) -> Option<String> {
        let value = match name {
            "ADAPTER_CATALOG" => &self.adapter_catalog,
            "ADAPTER_DEPLOY" => &self.adapter_deploy,
            "CF_ACCESS_AUD" => &self.cf_access_aud,
            "GIT_AUTO_PUSH" => &self.git_auto_push,
            "OIDC_CLIENT_ID" => &self.oidc_client_id,
            "PRESENCE_API_SECRET" => &self.presence_api_secret,
            "PRESENCE_API_URL" => &self.presence_api_url,
            "STATE_REPO_PATH" => &self.state_repo_path,
            _ => &None,
        };
        value.clone()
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

#[config::section]
fn app(env: &Env) -> App {
    let mut app = App::from_env(env);
    // In page titles.
    app.name = "App store".into();
    app
}

/// Without credentials the application refuses to start, instead of silently
/// showing no progress.
#[config::section]
fn broadcasting(env: &Env) -> Broadcasting {
    let mut broadcasting = Broadcasting::from_env(env);
    broadcasting.default = env
        .get("BROADCAST_CONNECTION")
        .unwrap_or_else(|| "reverb".into());
    broadcasting
}

/// Only reachable through the proxy, unless told otherwise.
#[config::section]
fn reverb(env: &Env) -> Reverb {
    let mut reverb = Reverb::from_env(env);
    reverb.host = env
        .get("REVERB_SERVER_HOST")
        .unwrap_or_else(|| "127.0.0.1".into());
    reverb
}
