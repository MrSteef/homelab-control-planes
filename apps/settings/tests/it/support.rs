pub use homelab_web::testing::*;
use laravel::testing::prelude::*;

pub fn create() -> Application {
    homelab_web::testing::create(
        settings::configure(),
        env!("CARGO_MANIFEST_DIR"),
        "https://settings.family.com",
        &[
            ("ADAPTER_CLOUDFLARE", "dry_run"),
            ("ADAPTER_HEALTH", "mock"),
            ("ADAPTER_SECRETS", "dev"),
        ],
    )
}
