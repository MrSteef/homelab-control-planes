use homelab_web::{Current, cloudflare::CloudflareSync};
use laravel::{
    inertia::{self, Props, props},
    prelude::*,
};

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let Some(current) = request.extension::<Current>() else {
            return Err(laravel::abort(401));
        };
        Ok(props! {
            user => current.user_prop(),
            if current.user.is_admin() {
                cloudflare => laravel::resolve::<CloudflareSync>().await?.status(),
            }
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
