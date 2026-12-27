//! App profiles: the three ways to change one, and the deviations.

use homelab_state_core::EntityKey;
use laravel::testing::{TestResponse, prelude::*};
use serde_json::{Value, json};

use crate::support::*;

async fn profile_etag(app: &Application, profile: &str) -> String {
    etag(app, EntityKey::AppsProfile(id(profile))).await
}

async fn user_etag(app: &Application, user: &str) -> Value {
    json!({ "etag": etag(app, EntityKey::AppsUser(id(user))).await })
}

/// Saves the profile `family` with other packages.
async fn edit_family(app: &Application, packages: &[&str], mode: &str) -> String {
    let body = json!({
        "etag": profile_etag(app, "family").await,
        "display_name": "Family Essentials",
        "packages": packages,
        "mode": mode,
    });
    let admin = sign_in(app, ADMIN);
    let response = admin.send("PUT", "/admin/profiles/family", body).await;
    response.assert_redirect();
    let state = state(app).await;
    state.validate().unwrap();
    let mut sorted = packages.to_vec();
    sorted.sort_unstable();
    let saved = &state.apps.profiles[&id("family")].packages;
    assert_eq!(json!(saved), json!(sorted));
    last_commit(app).await
}

fn targets(commit: &str) -> Vec<&str> {
    let mut targets: Vec<_> = commit
        .lines()
        .filter_map(|line| line.strip_prefix("Target-Entity: "))
        .collect();
    targets.sort_unstable();
    targets
}

// Mom has an entry on `family` with GIMP added. Brother has no entry, so he
// follows `family` because it is the default. Grandpa does as well, but is
// disabled.

const OLD: [&str; 3] = ["firefox", "libreoffice", "vlc"];

/// Adds two apps, of which Mom has one, and removes VLC.
const NEW: [&str; 4] = ["krita", "firefox", "gimp", "libreoffice"];

#[laravel::test(app = create)]
async fn profile_only_leaves_everybody_alone(app: Application) {
    let commit = edit_family(&app, &NEW, "profile_only").await;
    let users = state(&app).await.apps.users;
    assert_eq!(
        entry(&users[&id("mom")]),
        json!(["family", OLD, ["gimp"], []])
    );
    // He keeps what he had, so he needs an entry now.
    assert_eq!(
        entry(&users[&id("brother")]),
        json!(["family", OLD, [], []])
    );
    assert_eq!(targets(&commit), ["apps-profile:family"]);
    assert!(commit.contains("+gimp +krita -vlc for new users only"));
}

#[laravel::test(app = create)]
async fn sync_base_keeps_the_choices_of_users(app: Application) {
    let path = "/users/mom/packages/libreoffice";
    let mom = sign_in(&app, MOM);
    mom.send("DELETE", path, json!({})).await.assert_redirect();

    let commit = edit_family(&app, &NEW, "sync_base").await;
    let apps = state(&app).await.apps;
    let new = ["firefox", "gimp", "krita", "libreoffice"];
    assert_eq!(
        entry(&apps.users[&id("mom")]),
        json!(["family", new, [], ["libreoffice"]])
    );
    // Still follows the profile.
    assert!(!apps.users.contains_key(&id("brother")));
    assert_eq!(
        targets(&commit),
        ["apps-profile:family", "user:brother", "user:mom"]
    );
}

#[laravel::test(app = create)]
async fn force_sync_drops_choices_about_the_changed_packages(app: Application) {
    // Mom chose GIMP and Anki herself. First GIMP becomes part of the profile
    // for new users only, then it is removed for everybody.
    let mom = sign_in(&app, MOM);
    let path = "/users/mom/packages/anki";
    mom.send("PUT", path, json!({})).await.assert_redirect();
    let with_gimp = ["firefox", "gimp", "libreoffice", "vlc"];
    edit_family(&app, &with_gimp, "profile_only").await;

    let commit = edit_family(&app, &OLD, "force_sync").await;
    let users = state(&app).await.apps.users;
    assert_eq!(
        entry(&users[&id("mom")]),
        json!(["family", OLD, ["anki"], []])
    );
    assert_eq!(
        targets(&commit),
        ["apps-profile:family", "user:brother", "user:mom"]
    );
}

#[laravel::test(app = create)]
async fn the_preview_names_the_users_that_a_change_reaches(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let preview = async |packages: &str| {
        let path = format!("/admin/profiles/family/preview?packages={packages}");
        let response = admin.get(&path).await;
        response.assert_ok();
        serde_json::from_str::<Value>(&response.text()).unwrap()
    };
    let nobody = json!({ "changed": [], "overruled": [] });
    let before = head(&app).await;

    let krita = preview("firefox,krita,libreoffice,vlc").await;
    let both = json!({ "changed": ["Brother", "Mom"], "overruled": [] });
    assert_eq!(
        krita,
        json!({ "profile_only": nobody, "sync_base": both, "force_sync": both })
    );
    // Mom has it already.
    let gimp = preview("firefox,gimp,libreoffice,vlc").await;
    assert_eq!(gimp["sync_base"]["changed"], json!(["Brother"]));

    // She does not want VLC. Adding it again only matters by force.
    let path = "/users/mom/packages/vlc";
    let mom = sign_in(&app, MOM);
    mom.send("DELETE", path, json!({})).await.assert_redirect();
    edit_family(&app, &["firefox", "libreoffice"], "profile_only").await;
    let vlc = preview("firefox,libreoffice,vlc").await;
    assert_eq!(vlc["sync_base"], nobody);
    let overruled = json!({ "changed": ["Mom"], "overruled": ["Mom"] });
    assert_eq!(vlc["force_sync"], overruled);

    assert_eq!(preview("firefox,libreoffice").await["force_sync"], nobody);
    let path = "/admin/profiles/family/preview?packages=a..b";
    admin.get(path).await.assert_status(422);
    assert_ne!(head(&app).await, before);
    let after = head(&app).await;
    preview("").await;
    assert_eq!(head(&app).await, after);
}

#[laravel::test(app = create)]
async fn an_outdated_profile_is_a_conflict(app: Application) {
    let outdated = profile_etag(&app, "family").await;
    let edit = |name: &str| {
        json!({
            "etag": outdated,
            "display_name": name,
            "packages": OLD,
            "mode": "sync_base",
        })
    };
    let admin = sign_in(&app, ADMIN);
    // Other entities: an app of Mom, who is on this profile, and a profile.
    let mom = sign_in(&app, MOM);
    let response = mom.send("PUT", "/users/mom/packages/krita", json!({}));
    response.await.assert_redirect();
    let body = json!({ "id": "kids", "display_name": "Kids", "packages": [] });
    let response = admin.send("POST", "/admin/profiles", body).await;
    response.assert_redirect();

    let path = "/admin/profiles/family";
    let first = admin.send("PUT", path, edit("Everyone")).await;
    first.assert_redirect();
    let second = admin.send("PUT", path, edit("Nobody")).await;
    second.assert_status(409);
    assert_eq!(failure(&second)["is_conflict"], true);
    let profiles = state(&app).await.apps.profiles;
    assert_eq!(profiles[&id("family")].display_name, "Everyone");
}

async fn create_kids(app: &Application, id: &str) -> TestResponse {
    let body = json!({
        "id": id,
        "display_name": " Kids ",
        "packages": ["gcompris", "firefox", "firefox"],
    });
    let admin = sign_in(app, ADMIN);
    admin.send("POST", "/admin/profiles", body).await
}

#[laravel::test(app = create)]
async fn profiles_can_be_added_renamed_and_deleted(app: Application) {
    create_kids(&app, "kids").await.assert_redirect();
    let kids = state(&app).await.apps.profiles[&id("kids")].clone();
    assert_eq!(kids.display_name, "Kids");
    assert_eq!(json!(kids.packages), json!(["firefox", "gcompris"]));
    assert_eq!(targets(&last_commit(&app).await), ["apps-profile:kids"]);
    create_kids(&app, "kids").await.assert_status(422);
    create_kids(&app, "Not an ID").await.assert_status(422);

    let admin = sign_in(&app, ADMIN);
    let path = "/admin/profiles/kids";
    let body = json!({
        "etag": profile_etag(&app, "kids").await,
        "display_name": "Children",
        "packages": ["firefox", "gcompris"],
        "mode": "profile_only",
    });
    admin.send("PUT", path, body).await.assert_redirect();
    let kids = state(&app).await.apps.profiles[&id("kids")].clone();
    assert_eq!(kids.display_name, "Children");

    let body = json!({ "etag": profile_etag(&app, "kids").await });
    admin.send("DELETE", path, body).await.assert_redirect();
    assert!(!state(&app).await.apps.profiles.contains_key(&id("kids")));
}

#[laravel::test(app = create)]
async fn a_profile_in_use_cannot_be_deleted(app: Application) {
    let admin = sign_in(&app, ADMIN);
    // Stefan has the first. The second is only the default once Mom has moved.
    let response = admin.send(
        "POST",
        "/admin/profiles/developer/users/mom",
        user_etag(&app, "mom").await,
    );
    response.await.assert_redirect();
    for (profile, user) in [("developer", "user:stefan"), ("family", "default-profile")] {
        let body = json!({ "etag": profile_etag(&app, profile).await });
        let path = format!("/admin/profiles/{profile}");
        let response = admin.send("DELETE", &path, body).await;
        response.assert_status(422);
        let message = failure(&response)["message"].to_string();
        assert!(message.contains(user), "{message}");
    }
    assert_eq!(state(&app).await.apps.profiles.len(), 2);
}

#[laravel::test(app = create)]
async fn a_user_can_move_to_another_profile(app: Application) {
    let mom = sign_in(&app, MOM);
    for (method, package) in [
        ("PUT", "vscode"),
        ("DELETE", "vlc"),
        ("DELETE", "libreoffice"),
    ] {
        let path = format!("/users/mom/packages/{package}");
        mom.send(method, &path, json!({})).await.assert_redirect();
    }
    let admin = sign_in(&app, ADMIN);
    let path = "/admin/profiles/developer/users/mom";
    let etag = user_etag(&app, "mom").await;
    admin
        .send("POST", path, etag.clone())
        .await
        .assert_redirect();
    let state = state(&app).await;
    state.validate().unwrap();
    // Her choices stay where they still make a difference.
    let base = ["alacritty", "firefox", "git", "vlc", "vscode"];
    assert_eq!(
        entry(&state.apps.users[&id("mom")]),
        json!(["developer", base, ["gimp"], ["vlc"]])
    );
    assert_eq!(targets(&last_commit(&app).await), ["user:mom"]);
    admin.send("POST", path, etag).await.assert_status(409);
}

#[laravel::test(app = create)]
async fn another_profile_can_become_the_default(app: Application) {
    let body = json!({
        "etag": etag(&app, EntityKey::AppsDefault).await,
        "profile": "developer",
    });
    let admin = sign_in(&app, ADMIN);
    let response = admin.send("PUT", "/admin/default-profile", body).await;
    response.assert_redirect();
    assert_eq!(state(&app).await.apps.default_profile, id("developer"));
    // He has no entry of his own.
    let commit = last_commit(&app).await;
    assert!(commit.contains("Target-Entity: user:brother"));
}

/// The rows of the table of one profile, by user.
async fn matrix(app: &Application, profile: &str) -> Value {
    let page = props(&sign_in(app, ADMIN).get("/admin/profiles").await);
    let profiles = page["profiles"].as_array().unwrap();
    let found = profiles.iter().find(|found| found["id"] == profile);
    let users = found.unwrap()["users"].as_array().unwrap();
    users
        .iter()
        .map(|user| {
            let columns = ["status", "add", "remove", "missed_add", "missed_remove"];
            let row = columns.map(|column| user[column].clone());
            (user["id"].as_str().unwrap().to_owned(), json!(row))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[laravel::test(app = create)]
async fn every_profile_shows_who_deviates_and_how(app: Application) {
    assert_eq!(
        matrix(&app, "developer").await,
        json!({
            // Also misses VS Code, which was added to the profile.
            "stefan": ["user_override", ["kdePackages.kdenlive"], ["vlc"], ["vscode"], []],
        })
    );
    edit_family(&app, &["firefox", "krita", "vlc"], "profile_only").await;
    assert_eq!(
        matrix(&app, "family").await,
        json!({
            "brother": ["outdated_default", [], [], ["krita"], ["libreoffice"]],
            "grandpa": ["in_sync", [], [], [], []],
            "mom": ["user_override", ["gimp"], [], ["krita"], ["libreoffice"]],
        })
    );
}

#[laravel::test(app = create)]
async fn a_user_can_be_synced_to_the_profile(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let path = "/admin/profiles/developer/users/stefan/sync";
    let etag = user_etag(&app, "stefan").await;
    let wrong = "/admin/profiles/family/users/stefan/sync";
    admin
        .send("POST", wrong, etag.clone())
        .await
        .assert_status(422);
    admin
        .send("POST", path, etag.clone())
        .await
        .assert_redirect();
    assert_eq!(
        matrix(&app, "developer").await,
        json!({ "stefan": ["in_sync", [], [], [], []] })
    );
    assert_eq!(targets(&last_commit(&app).await), ["user:stefan"]);
    admin.send("POST", path, etag).await.assert_status(409);

    // Without an entry there is nothing to do.
    let before = head(&app).await;
    let path = "/admin/profiles/family/users/brother/sync";
    let etag = user_etag(&app, "brother").await;
    admin.send("POST", path, etag).await.assert_redirect();
    assert_eq!(head(&app).await, before);
}
