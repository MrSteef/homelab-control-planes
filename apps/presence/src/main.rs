use std::{env, error::Error, process::ExitCode, sync::Arc};

use homelab_state_core::{AppInfo, StateRepo, StateRepoConfig};
use presence::{App, config::Config, retention, router, store::Store, system_clock};
use tokio::{
    net::TcpListener,
    signal::unix::{SignalKind, signal},
};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn serve() -> Result<(), Box<dyn Error>> {
    let config = Config::from_lookup(|name| env::var(name).ok())?;
    let info = AppInfo {
        name: "presence".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    };
    let repo = StateRepo::open(StateRepoConfig::from_env(info)?).await?;
    let store = Store::open(&config.database).await?;
    let app = App::new(repo, store, config.secret, system_clock);
    tokio::spawn(retention::run(Arc::clone(&app)));

    let listener = TcpListener::bind(config.address).await?;
    tracing::info!("listening on http://{}", config.address);
    let mut terminate = signal(SignalKind::terminate())?;
    let shutdown = async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    };
    axum::serve(listener, router(app))
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}
