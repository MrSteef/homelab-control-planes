use std::{io, sync::Arc};

use homelab_adapters::{HttpPresenceClient, PresenceAdapter};
use homelab_auth::{AuthConfig, Authenticator};
use homelab_state_core::{AppInfo, StateRepo, StateRepoConfig, model::CoreService};
use laravel::{
    config::{Config, Env},
    container::{Container, Registrar},
    crypt::Encrypter,
    foundation::ServiceProvider,
    http::middleware::{ConvertEmptyStringsToNull, TrimStrings, TrustHosts},
};

use crate::{Homelab, error, middleware::authenticate};

/// Which web app this is.
#[derive(Debug, Clone, Copy)]
pub struct WebApp {
    /// Its domains, and its name in the presence service.
    pub service: CoreService,
    /// In page titles.
    pub title: &'static str,
    /// In the audit trail.
    pub name: &'static str,
    pub version: &'static str,
}

/// Turns an application into a web app of the homelab: `authenticate` comes
/// first in its `web` group, and [`StateRepo`], [`Authenticator`] and
/// [`PresenceAdapter`] are available.
pub struct HomelabServiceProvider(pub WebApp);

impl ServiceProvider for HomelabServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        config.set(Homelab::from_env(env));
        self.0.title.clone_into(&mut config.app.name);
    }

    fn register(&self, app: &mut Registrar) {
        app.instance(self.0);
        self.services(app);

        let middleware = app.middleware();
        // Handlers read JSON into the exact types of the state files, where an
        // empty string is not `null` and a password may end in a space.
        middleware.remove::<TrimStrings>();
        middleware.remove::<ConvertEmptyStringsToNull>();
        // cloudflared and Caddy run on the same machine. They do not overwrite
        // `X-Forwarded-Host`, so that one is ignored.
        middleware.trust_proxies(["127.0.0.0/8", "::1"]);
        middleware.trust_forwarded_headers(["X-Forwarded-For", "X-Forwarded-Proto"]);
        // `authenticate` checks the host, because the allowed ones are in
        // `system.json`.
        middleware.remove::<TrustHosts>();
        middleware.web(|web| {
            // Before everything else, also for unknown paths.
            web.prepend(authenticate);
        });

        error::register(app.errors());
    }

    /// Builds the services, so that a missing or wrong variable stops the start
    /// instead of failing the first request.
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        // Without this, every page would fail on its session cookie.
        Encrypter::from_config(&app.config().app)
            .map_err(|error| io::Error::other(format!("APP_KEY: {error}")))?;
        app.resolve::<Authenticator>().await?;
        app.resolve::<dyn PresenceAdapter>().await?;
        Ok(())
    }
}

impl HomelabServiceProvider {
    fn services(&self, app: &mut Registrar) {
        let WebApp { name, version, .. } = self.0;
        app.singleton(async move |app| {
            let env = app.config().section::<Homelab>();
            let info = AppInfo {
                name: name.into(),
                version: version.into(),
            };
            let config = StateRepoConfig::from_lookup(info, |name| env.lookup(name))?;
            Ok(StateRepo::open(config).await?)
        });
        // The issuers are read once. Changing the identity domain or the
        // Cloudflare team needs a restart.
        app.singleton(async |app| {
            let system = app
                .resolve::<StateRepo>()
                .await?
                .read_snapshot()
                .await?
                .state
                .system;
            let env = app.config().section::<Homelab>();
            let config = AuthConfig::from_lookup(&system, |name| env.lookup(name))?;
            Ok(Authenticator::from_config(&config)?)
        });
        app.singleton_as(async |app| {
            let env = app.config().section::<Homelab>();
            let client = HttpPresenceClient::from_lookup(|name| env.lookup(name))?;
            let client: Arc<dyn PresenceAdapter> = Arc::new(client);
            Ok(client)
        });
    }
}
