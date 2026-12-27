//! How far the rollout of the latest change is.

use homelab_web::Current;
use laravel::prelude::*;

use crate::services::{DeployStatus, Deployments};

/// Open pages ask for this every second or two while a deploy runs. It says
/// nothing about who changed what.
pub async fn show(_: Current, deployments: Inject<Deployments>) -> Json<Option<DeployStatus>> {
    Json(deployments.status())
}
