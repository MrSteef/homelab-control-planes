use homelab_auth::AuthenticatedUser;
use homelab_web::{Current, cloudflare::CloudflareSync};
use laravel::{
    http::{Next, middleware},
    inertia::{self, Props, props},
    prelude::*,
};

fn may_enter(user: &AuthenticatedUser) -> bool {
    user.features.projects || user.is_admin()
}

/// Everyone else cannot have projects. Pages explain that.
#[middleware]
pub async fn require_projects(
    current: Current,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if may_enter(&current.user) {
        return Ok(next.run(request).await);
    }
    if request.method() != "GET" || request.wants_json() {
        laravel::abort!(403, "Projects are not enabled for you.");
    }
    let page = inertia::render("NoAccess", ());
    Ok((StatusCode::FORBIDDEN, page).into_response())
}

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
