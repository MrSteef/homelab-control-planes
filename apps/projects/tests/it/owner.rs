//! What owners can do with their own projects, and where that ends.

use homelab_state_core::EntityKey;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

fn ids(page: &Value) -> Vec<&str> {
    let projects = page["projects"].as_array().unwrap();
    projects.iter().map(|p| p["id"].as_str().unwrap()).collect()
}

#[laravel::test(app = create)]
async fn owners_only_see_their_own_projects(app: Application) {
    let mom = sign_in(&app, MOM);
    // The filter is for admins.
    for path in ["/", "/?show=others", "/?show=all"] {
        let page = mom.get(path).await;
        let page = props(&page);
        assert_eq!(ids(&page), [RECIPES, BLOG], "{path}");
        assert_eq!(page["show"], "mine");
        assert_eq!(page["cloudflare"], Value::Null);
    }
    let page = props(&mom.get("/").await);
    assert_eq!(
        page["projects"][1],
        json!({
            "id": BLOG,
            "display_name": "Garden Blog",
            "description": "Mom's gardening blog",
            "kind": "wordpress",
            "owner": "Mom",
            "environments": [
                {
                    "name": "staging",
                    "enabled": true,
                    "host": "garden-staging.family.com",
                    "is_public": false,
                },
                {
                    "name": "production",
                    "enabled": true,
                    "host": "garden.family.com",
                    "is_public": true,
                },
            ],
        })
    );
}

#[laravel::test(app = create)]
async fn the_page_of_an_owner_has_no_admin_choices(app: Application) {
    let page = props(&sign_in(&app, MOM).get("/projects/moms-garden-blog").await);
    assert_eq!(page["project"]["protect_wp_admin"], true);
    assert_eq!(page["choices"]["groups"][0]["id"], "family");
    assert_eq!(page["choices"].get("admin"), None);
    // Nothing private about other people.
    assert!(!page.to_string().contains(BROTHER));
}

#[laravel::test(app = create)]
async fn owners_choose_who_can_preview_staging(app: Application) {
    let response = save(&app, MOM, BLOG, |project| {
        let exposure = &mut project["staging"]["exposure"];
        exposure["allowed_groups"] = json!(["friends"]);
        exposure["allowed_users"] = json!(["brother"]);
    })
    .await;
    response.assert_redirect();
    let saved = form(&app, BLOG).await["project"]["staging"]["exposure"].clone();
    assert_eq!(saved["allowed_groups"], json!(["friends"]));
    assert_eq!(saved["allowed_users"], json!(["brother"]));

    let commit = last_commit(&app).await;
    assert!(commit.starts_with("Edit project Garden Blog: staging\n"));
    assert_eq!(targets(&commit), ["project:moms-garden-blog", "user:mom"]);
    for trailer in [
        "Initiated-By: mom",
        "Change-Summary: Edit project Garden Blog: staging",
        "Origin-Host: projects.family.com",
        "Client-Device: Firefox on Linux",
        "Client-IP: 203.0.113.9",
        "App-Version: ",
    ] {
        assert!(commit.contains(trailer), "{trailer} in {commit}");
    }
    let unknown = save(&app, MOM, BLOG, |project| {
        project["staging"]["exposure"]["allowed_users"] = json!(["nobody"]);
    })
    .await;
    unknown.assert_status(422);
    let details = json_of(&unknown)["details"].to_string();
    assert!(details.contains("user nobody does not exist"), "{details}");
}

#[laravel::test(app = create)]
async fn owners_turn_environments_on_and_off(app: Application) {
    let mom = sign_in(&app, MOM);
    for (environment, enabled, state) in [
        ("staging", false, "disabled"),
        ("staging", true, "enabled"),
        ("production", false, "disabled"),
    ] {
        let before = form(&app, BLOG).await["project"].clone();
        let path = format!("/projects/moms-garden-blog/{environment}/state");
        let body = json!({ "enabled": enabled });
        mom.send("PUT", &path, body).await.assert_redirect();
        let mut expected = before;
        expected[environment]["state"] = state.into();
        assert_eq!(form(&app, BLOG).await["project"], expected);
        let commit = last_commit(&app).await;
        assert_eq!(targets(&commit), ["project:moms-garden-blog", "user:mom"]);
    }
    // Nobody chose a domain for this one yet.
    let path = "/projects/family-recipes/production/state";
    let response = mom.send("PUT", path, json!({ "enabled": true })).await;
    response.assert_status(422);
    let path = "/projects/family-recipes/testing/state";
    let response = mom.send("PUT", path, json!({ "enabled": true })).await;
    response.assert_status(404);
}

#[laravel::test(app = create)]
async fn owners_change_branches_and_mirrors(app: Application) {
    let response = save(&app, BROTHER, STATS, |project| {
        project["description"] = "Who wins?".into();
        project["production"]["state"] = "enabled".into();
        project["production"]["branch"] = "develop".into();
        project["repo"] = json!({
            "mode": "forgejo_primary",
            "repo": "brother/game-stats",
            "github_push_mirror": {
                "owner": "brother-example",
                "repo": "stats",
                "visibility": "public",
                "branches": ["develop"],
            },
        });
    })
    .await;
    response.assert_redirect();
    let project = form(&app, STATS).await["project"].clone();
    assert_eq!(project["production"]["branch"], "develop");
    assert_eq!(project["repo"]["github_push_mirror"]["repo"], "stats");
}

/// Everything that is refused on `project` for its owner, but not for an admin.
async fn only_for_admins(app: &Application, owner: &str, project: &str, changes: &[Case]) {
    let before = head(app).await;
    for (what, change) in changes {
        let response = save(app, owner, project, *change).await;
        assert_eq!(response.status(), 403, "{what}");
        // Hidden next to something that is allowed.
        let response = save(app, owner, project, |project| {
            project["description"] = "Harmless".into();
            change(project);
        })
        .await;
        assert_eq!(response.status(), 403, "{what}");
    }
    assert_eq!(head(app).await, before);
    for (what, change) in changes {
        let response = save(app, ADMIN, project, *change).await;
        assert_eq!(response.status(), 303, "{what}: {}", response.text());
    }
}

#[laravel::test(app = create)]
async fn owners_cannot_change_admin_fields_of_a_website(app: Application) {
    only_for_admins(
        &app,
        MOM,
        BLOG,
        &[
            ("domains", |project| {
                project["production"]["domains"]["canonical"] = "roses.family.com".into();
            }),
            ("more domains", |project| {
                project["staging"]["domains"]["additional"] = json!(["roses.me.com"]);
            }),
            ("exposure", |project| {
                project["staging"]["exposure"] = json!({ "type": "cloudflare_public" });
            }),
            ("protection", |project| {
                project["protect_wp_admin"] = false.into();
            }),
            ("PHP", |project| project["php_version"] = "8.4".into()),
            ("removal", |project| {
                project["staging"] = json!({ "state": "initial" });
            }),
            ("setup", |project| {
                project["staging"] = json!({
                    "state": "enabled",
                    "domains": { "canonical": "new.family.com", "additional": [] },
                    "exposure": { "type": "cloudflare_public" },
                });
            }),
            ("owner", |project| project["owner"] = "brother".into()),
        ],
    )
    .await;
}

#[laravel::test(app = create)]
async fn owners_cannot_change_admin_fields_of_an_app(app: Application) {
    only_for_admins(
        &app,
        BROTHER,
        STATS,
        &[
            ("mail", |project| {
                project["internal_bindings"]["mail_service"] = "mom".into();
            }),
            ("AI", |project| {
                project["internal_bindings"]["llm_access"] = true.into();
            }),
            ("data", |project| {
                project["internal_bindings"]["persistent_data"] = true.into();
            }),
            ("roles", |project| {
                project["ecosystem_roles"] = json!(["player"]);
            }),
            ("domains", |project| {
                project["production"]["domains"]["canonical"] = "stats.family.com".into();
            }),
            // Someone else's code would be deployed, or pushed to GitHub.
            ("repository", |project| {
                project["repo"]["repo"] = "stefan/mail-guard".into();
            }),
        ],
    )
    .await;
}

#[laravel::test(app = create)]
async fn both_owners_see_a_handover_in_their_activity(app: Application) {
    let response = save(&app, ADMIN, BLOG, |project| {
        project["owner"] = "brother".into();
    })
    .await;
    response.assert_redirect();
    let commit = last_commit(&app).await;
    assert_eq!(
        targets(&commit),
        ["project:moms-garden-blog", "user:brother", "user:mom"]
    );
    let mom = sign_in(&app, MOM).get("/projects/moms-garden-blog").await;
    mom.assert_status(403);
}

#[laravel::test(app = create)]
async fn only_a_change_of_the_same_project_is_a_conflict(app: Application) {
    let mut first = form(&app, BLOG).await;
    first["project"]["description"] = "First".into();
    let mut second = first.clone();
    second["project"]["description"] = "Second".into();

    // Other projects, files and people do not matter.
    let other = save(&app, MOM, RECIPES, |p| p["description"] = "Soup".into()).await;
    other.assert_redirect();
    edit(&app, |state| {
        let mom = state.access.users.get_mut(&id("mom")).unwrap();
        mom.features.code = true;
    })
    .await;
    let mom = sign_in(&app, MOM);
    let path = "/projects/moms-garden-blog";
    mom.send("PUT", path, first).await.assert_redirect();

    let refused = mom.send("PUT", path, second).await;
    refused.assert_status(409);
    assert_eq!(json_of(&refused)["is_conflict"], true);
    let saved = form(&app, BLOG).await;
    assert_eq!(saved["project"]["description"], "First");
    let current = etag(&app, EntityKey::Project(id(BLOG))).await;
    assert_eq!(saved["etag"], current);
}

#[laravel::test(app = create)]
async fn dangerous_or_unknown_input_is_refused(app: Application) {
    let changes: [Case; 8] = [
        ("option as branch", |project| {
            project["production"]["branch"] = "--upload-pack=evil".into();
        }),
        ("branch with spaces", |project| {
            project["production"]["branch"] = "a b".into();
        }),
        ("path as GitHub owner", |project| {
            project["repo"]["github"]["owner"] = "../x".into();
        }),
        ("no branches", |project| {
            project["repo"]["github"]["branches"] = json!([]);
        }),
        ("no name", |project| project["display_name"] = " ".into()),
        ("unknown field", |project| project["secret"] = "x".into()),
        ("field of another state", |project| {
            project["staging"]["branch"] = "main".into();
        }),
        ("another kind", |project| {
            *project = json!({
                "display_name": "Game Stats",
                "description": "",
                "owner": "brother",
                "kind": "wordpress",
                "php_version": "8.3",
                "protect_wp_admin": true,
                "staging": { "state": "initial" },
                "production": { "state": "initial" },
            });
        }),
    ];
    let before = head(&app).await;
    for (what, change) in changes {
        for email in [BROTHER, ADMIN] {
            let response = save(&app, email, STATS, change).await;
            assert_eq!(response.status(), 422, "{what}");
        }
    }
    assert_eq!(head(&app).await, before);
}
