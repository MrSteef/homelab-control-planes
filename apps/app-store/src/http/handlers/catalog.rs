//! The shelf, and searching everything else.

use homelab_adapters::{PackageCatalogAdapter, catalog::CatalogPackage};
use homelab_state_core::model::PackageName;
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::Serialize;
use serde_json::json;

use super::{UserOption, parse_id};
use crate::{error, http::Current};

const MAX_RESULTS: usize = 100;

#[laravel::query]
pub struct ForUser {
    /// Admins can look at somebody else's page.
    pub user: Option<String>,
}

/// A package that somebody has, but that is not on the shelf.
#[derive(Serialize)]
struct OtherPackage {
    attr: PackageName,
    /// `None` if it is not a desktop app that the catalog knows.
    details: Option<CatalogPackage>,
}

pub async fn index(
    current: Current,
    query: Query<ForUser>,
    catalog: Inject<dyn PackageCatalogAdapter>,
) -> laravel::Result<Page> {
    let requested = query.user.as_deref().map(parse_id).transpose()?;
    let (id, user) = current.subject(requested)?;
    let state = current.state();
    let entry = state.apps.resolve_user(&id).map_err(error::state)?;
    let profile = state.apps.profiles.get(&entry.profile);

    let shelf = catalog.curated().await.map_err(|e| error::adapter(&e))?;
    let mut others = Vec::new();
    for attr in entry.base_packages.union(&entry.add) {
        if shelf.iter().any(|package| package.attr == *attr) {
            continue;
        }
        others.push(OtherPackage {
            attr: attr.clone(),
            details: catalog.get(attr).await.map_err(|e| error::adapter(&e))?,
        });
    }

    Ok(inertia::render(
        "Catalog",
        props! {
            subject => json!({ "id": id, "display_name": user.display_name }),
            profile => profile.map(|profile| &profile.display_name),
            apps => json!({
                "base_packages": entry.base_packages,
                "add": entry.add,
                "remove": entry.remove,
            }),
            shelf,
            others,
            if current.user.is_admin() {
                users => state
                    .access
                    .users
                    .iter()
                    .map(|(id, user)| UserOption {
                        id,
                        display_name: &user.display_name,
                        enabled: user.enabled,
                    })
                    .collect::<Vec<_>>(),
            }
        },
    ))
}

#[laravel::query]
pub struct Search {
    pub q: Option<String>,
}

/// Searches every desktop app. Without a query it lists them by name.
pub async fn search(
    _: Current,
    query: Query<Search>,
    catalog: Inject<dyn PackageCatalogAdapter>,
) -> laravel::Result<Json<Vec<CatalogPackage>>> {
    let query = query.q.as_deref().unwrap_or_default();
    let found = catalog.search(query, MAX_RESULTS).await;
    found.map(Json).map_err(|e| error::adapter(&e))
}
