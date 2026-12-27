use laravel::config::{self, Env, Section, app::App, server::Server};

/// The variables from section 4 of `docs/SPEC.md`. The shared crates check
/// them.
#[derive(Clone, Section)]
pub struct Homelab {
    #[env("ADAPTER_CLOUDFLARE")]
    adapter_cloudflare: Option<String>,
    #[env("ADAPTER_HEALTH")]
    adapter_health: Option<String>,
    #[env("ADAPTER_SECRETS")]
    adapter_secrets: Option<String>,
    #[env("CF_ACCESS_ALLOWED_IDPS")]
    cf_access_allowed_idps: Option<String>,
    #[env("CF_ACCESS_AUD")]
    cf_access_aud: Option<String>,
    #[env("CLOUDFLARE_ACCOUNT_ID")]
    cloudflare_account_id: Option<String>,
    #[env("CLOUDFLARE_API_TOKEN")]
    cloudflare_api_token: Option<String>,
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
}

impl Homelab {
    /// The shared crates read their variables by name.
    pub fn lookup(&self, name: &str) -> Option<String> {
        let value = match name {
            "ADAPTER_CLOUDFLARE" => &self.adapter_cloudflare,
            "ADAPTER_HEALTH" => &self.adapter_health,
            "ADAPTER_SECRETS" => &self.adapter_secrets,
            "CF_ACCESS_ALLOWED_IDPS" => &self.cf_access_allowed_idps,
            "CF_ACCESS_AUD" => &self.cf_access_aud,
            "CLOUDFLARE_ACCOUNT_ID" => &self.cloudflare_account_id,
            "CLOUDFLARE_API_TOKEN" => &self.cloudflare_api_token,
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
    app.name = "Settings".into();
    app
}
