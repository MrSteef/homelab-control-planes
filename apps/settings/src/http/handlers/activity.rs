//! The activity log.

use homelab_state_core::{LogFilter, LogQuery, LogViewer, StateRepo, diff::FileDiff};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};

use super::user_options;
use crate::{
    error,
    http::{Current, saved_and_synced},
};

const PAGE_SIZE: usize = 25;

#[laravel::query]
#[derive(serde::Serialize)]
pub struct Filters {
    /// From 1.
    pub page: Option<usize>,
    /// Such as `user:mom`.
    pub target: Option<String>,
    pub by: Option<String>,
    pub text: Option<String>,
    /// Unix seconds.
    pub since: Option<i64>,
    pub until: Option<i64>,
}

pub async fn index(
    current: Current,
    repo: Inject<StateRepo>,
    Query(filters): Query<Filters>,
) -> laravel::Result<Page> {
    let page = filters.page.unwrap_or(1).max(1);
    let given = |value: &Option<String>| value.clone().filter(|text| !text.is_empty());
    // Decides what is visible, whatever the filters ask for.
    let viewer = current.viewer();
    let query = LogQuery {
        filter: LogFilter {
            target: given(&filters.target),
            initiated_by: given(&filters.by),
            text: given(&filters.text),
            since: filters.since,
            until: filters.until,
        },
        skip: page.saturating_sub(1).saturating_mul(PAGE_SIZE),
        // One more, to know whether there is a next page.
        limit: PAGE_SIZE.saturating_add(1),
        viewer: viewer.clone(),
    };
    let mut entries = repo.log(&query).await.map_err(error::state)?;
    let has_more = entries.len() > PAGE_SIZE;
    entries.truncate(PAGE_SIZE);
    Ok(inertia::render(
        "Activity",
        props! {
            entries,
            page,
            has_more,
            filters,
            if viewer == LogViewer::Admin {
                users => user_options(current.state()),
                targets => current
                    .snapshot
                    .etags()
                    .keys()
                    .map(|key| homelab_state_core::TargetEntity::from(key.clone()).to_string())
                    .collect::<std::collections::BTreeSet<_>>(),
            }
        },
    ))
}

pub async fn diff(
    current: Current,
    repo: Inject<StateRepo>,
    Params(sha): Params<String>,
) -> laravel::Result<Json<Vec<FileDiff>>> {
    repo.diff(&current.viewer(), &sha)
        .await
        .map(Json)
        .map_err(error::state)
}

pub async fn revert(
    current: Current,
    repo: Inject<StateRepo>,
    Params(sha): Params<String>,
) -> laravel::Result<Redirect> {
    let commit = repo
        .commit(&LogViewer::Admin, &sha)
        .await
        .map_err(error::state)?;
    let summary = format!("Undo \"{}\"", commit.summary);
    let mutation = repo
        .revert(&commit.sha, current.meta(Vec::new(), summary))
        .await
        .map_err(error::state)?;
    saved_and_synced(&mutation, "The change was undone.").await
}
