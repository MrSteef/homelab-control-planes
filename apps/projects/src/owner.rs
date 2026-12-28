//! What owners who are not admins may change about their project.

use homelab_state_core::model::{
    Exposure, GitEnvironment, Project, ProjectKind, RepoConfig, WpEnvironment,
};

/// Whether only an admin may turn `before` into `after`.
///
/// Everything that is not listed in [`with_owner_edits`] is for admins, so a
/// field that is added later is as well.
pub fn needs_admin(before: &Project, after: &Project) -> bool {
    with_owner_edits(before, after) != *after
}

/// `before` with those changes from `wanted` that its owner may make.
fn with_owner_edits(before: &Project, wanted: &Project) -> Project {
    let mut project = before.clone();
    project.display_name.clone_from(&wanted.display_name);
    project.description.clone_from(&wanted.description);
    match (&mut project.kind, &wanted.kind) {
        (
            ProjectKind::GitApp {
                repo,
                staging,
                production,
                ..
            },
            ProjectKind::GitApp {
                repo: wanted_repo,
                staging: wanted_staging,
                production: wanted_production,
                ..
            },
        ) => {
            // Another path could be somebody else's repository, which would
            // then be deployed here or mirrored to GitHub.
            if path(repo) == path(wanted_repo) {
                repo.clone_from(wanted_repo);
            }
            *staging = git_environment(staging, wanted_staging);
            *production = git_environment(production, wanted_production);
        }
        (
            ProjectKind::WordPress {
                staging,
                production,
                ..
            },
            ProjectKind::WordPress {
                staging: wanted_staging,
                production: wanted_production,
                ..
            },
        ) => {
            *staging = wp_environment(staging, wanted_staging);
            *production = wp_environment(production, wanted_production);
        }
        _ => {}
    }
    project
}

/// The repository at Forgejo.
fn path(repo: &RepoConfig) -> &str {
    match repo {
        RepoConfig::ForgejoPrimary { repo, .. } | RepoConfig::GithubPrimary { repo, .. } => repo,
    }
}

/// On or off, the branch and the audience. Setting an environment up, or
/// removing it, is about its domains.
fn git_environment(before: &GitEnvironment, wanted: &GitEnvironment) -> GitEnvironment {
    let (domains, exposure) = match before {
        GitEnvironment::Initial => return GitEnvironment::Initial,
        GitEnvironment::Disabled {
            domains, exposure, ..
        }
        | GitEnvironment::Enabled {
            domains, exposure, ..
        } => (domains.clone(), exposure),
    };
    match wanted {
        GitEnvironment::Initial => before.clone(),
        GitEnvironment::Disabled {
            branch,
            exposure: wanted,
            ..
        } => GitEnvironment::Disabled {
            branch: branch.clone(),
            domains,
            exposure: audience(exposure, wanted),
        },
        GitEnvironment::Enabled {
            branch,
            exposure: wanted,
            ..
        } => GitEnvironment::Enabled {
            branch: branch.clone(),
            domains,
            exposure: audience(exposure, wanted),
        },
    }
}

fn wp_environment(before: &WpEnvironment, wanted: &WpEnvironment) -> WpEnvironment {
    let (domains, exposure) = match before {
        WpEnvironment::Initial => return WpEnvironment::Initial,
        WpEnvironment::Disabled { domains, exposure }
        | WpEnvironment::Enabled { domains, exposure } => (domains.clone(), exposure),
    };
    match wanted {
        WpEnvironment::Initial => before.clone(),
        WpEnvironment::Disabled {
            exposure: wanted, ..
        } => WpEnvironment::Disabled {
            domains,
            exposure: audience(exposure, wanted),
        },
        WpEnvironment::Enabled {
            exposure: wanted, ..
        } => WpEnvironment::Enabled {
            domains,
            exposure: audience(exposure, wanted),
        },
    }
}

/// Other groups and users, but not another way of being exposed.
fn audience(before: &Exposure, wanted: &Exposure) -> Exposure {
    match (before, wanted) {
        (Exposure::InternalOnly { .. }, Exposure::InternalOnly { .. })
        | (Exposure::CloudflareProtected { .. }, Exposure::CloudflareProtected { .. }) => {
            wanted.clone()
        }
        _ => before.clone(),
    }
}
