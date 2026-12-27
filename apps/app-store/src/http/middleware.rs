use homelab_auth::AuthenticatedUser;
use homelab_web::Current;
use laravel::{
    http::{Next, middleware},
    inertia::{self, Props, props},
    prelude::*,
};

use crate::services::Deployments;

/// Whether someone has a desktop or Chromebook to install apps on.
fn may_enter(user: &AuthenticatedUser) -> bool {
    user.features.web_desktop || user.features.chromebook || user.is_admin()
}

/// Everyone else has nothing to install apps on. Pages explain that.
#[middleware]
pub async fn require_desktop(
    current: Current,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if may_enter(&current.user) {
        return Ok(next.run(request).await);
    }
    if request.method() != "GET" || request.wants_json() {
        laravel::abort!(403, "Desktop access is not enabled for you.");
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
            if may_enter(&current.user) {
                deploy => laravel::resolve::<Deployments>().await?.status(),
            }
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
