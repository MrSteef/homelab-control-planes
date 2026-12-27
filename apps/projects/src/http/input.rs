//! Checks on what people type, on top of the invariants of `docs/SCHEMAS.md`.
//! Owners can type some of these, and they end up in commands on the server.

use homelab_state_core::{
    canonical::parse_strict,
    model::{GitEnvironment, GithubMirror, Project, ProjectKind, RepoConfig},
};
use homelab_web::{error::invalid, input::name};
use serde_json::Value;

/// Reads a project strictly: a field that does not belong there is an error.
pub fn project(value: &Value) -> laravel::Result<Project> {
    let mut project: Project = parse_strict(&value.to_string()).map_err(invalid)?;
    project.display_name = name(&project.display_name)?;
    project.description = project.description.trim().to_owned();
    if project.description.chars().count() > 500 || project.description.contains(char::is_control) {
        return Err(invalid(
            "A description is one line of at most 500 characters.",
        ));
    }
    match &project.kind {
        ProjectKind::GitApp {
            repo,
            staging,
            production,
            ..
        } => {
            check_repo(repo)?;
            for environment in [staging, production] {
                if let GitEnvironment::Disabled { branch, .. }
                | GitEnvironment::Enabled { branch, .. } = environment
                {
                    check_branch(branch)?;
                }
            }
        }
        ProjectKind::WordPress { php_version, .. } => {
            let is_number =
                |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            let parts = php_version.split_once('.');
            if !parts.is_some_and(|(major, minor)| is_number(major) && is_number(minor)) {
                return Err(invalid("The PHP version looks like 8.3."));
            }
        }
    }
    Ok(project)
}

fn check_repo(repo: &RepoConfig) -> laravel::Result<()> {
    let (path, mirror) = match repo {
        RepoConfig::ForgejoPrimary {
            repo,
            github_push_mirror,
        } => (repo, github_push_mirror.as_ref()),
        RepoConfig::GithubPrimary { repo, github } => (repo, Some(github)),
    };
    let is_path = path
        .split_once('/')
        .is_some_and(|(owner, repo)| is_repo_name(owner) && is_repo_name(repo));
    if !is_path {
        return Err(invalid("The repository looks like owner/name."));
    }
    mirror.map_or(Ok(()), check_mirror)
}

fn check_mirror(mirror: &GithubMirror) -> laravel::Result<()> {
    if !is_repo_name(&mirror.owner) || !is_repo_name(&mirror.repo) {
        return Err(invalid(
            "The owner and repository at GitHub are names such as my-app.",
        ));
    }
    if mirror.branches.is_empty() {
        return Err(invalid("Choose at least one branch to mirror."));
    }
    mirror.branches.iter().try_for_each(|b| check_branch(b))
}

fn is_repo_name(name: &str) -> bool {
    name.len() <= 100
        && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Stricter than Git itself, which also allows most symbols.
fn check_branch(branch: &str) -> laravel::Result<()> {
    let is_valid = branch.len() <= 200
        && !branch.contains("..")
        && branch.split('/').all(|part| {
            is_repo_name(part)
                && !part.ends_with('.')
                && !std::path::Path::new(part)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("lock"))
        });
    if is_valid {
        Ok(())
    } else {
        Err(invalid(format!("{branch:?} is not a branch name.")))
    }
}
