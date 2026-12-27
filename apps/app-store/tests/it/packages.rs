//! Installing, removing and resetting apps.

use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

/// Makes a change that must work, and returns the entry of the user.
async fn change(app: &Application, email: &str, method: &str, path: &str) -> Value {
    let response = sign_in(app, email).send(method, path, json!({})).await;
    response.assert_redirect();
    let state = state(app).await;
    state.validate().unwrap();
    let user = path.split('/').nth(2).unwrap();
    entry(&state.apps.users[&id(user)])
}

const BASE: [&str; 3] = ["firefox", "libreoffice", "vlc"];

#[laravel::test(app = create)]
async fn install_remove_and_reset(app: Application) {
    let steps = [
        // Sorted, whatever the order of the clicks.
        ("PUT", "packages/krita", json!(["gimp", "krita"]), json!([])),
        (
            "PUT",
            "packages/anki",
            json!(["anki", "gimp", "krita"]),
            json!([]),
        ),
        (
            "DELETE",
            "packages/gimp",
            json!(["anki", "krita"]),
            json!([]),
        ),
        // Part of the profile.
        (
            "DELETE",
            "packages/vlc",
            json!(["anki", "krita"]),
            json!(["vlc"]),
        ),
        (
            "DELETE",
            "packages/firefox",
            json!(["anki", "krita"]),
            json!(["firefox", "vlc"]),
        ),
        (
            "PUT",
            "packages/firefox",
            json!(["anki", "krita"]),
            json!(["vlc"]),
        ),
        (
            "POST",
            "packages/vlc/reset",
            json!(["anki", "krita"]),
            json!([]),
        ),
        ("POST", "packages/anki/reset", json!(["krita"]), json!([])),
        ("DELETE", "packages/vlc", json!(["krita"]), json!(["vlc"])),
        ("POST", "reset", json!([]), json!([])),
    ];
    for (method, path, add, remove) in steps {
        let after = change(&app, MOM, method, &format!("/users/mom/{path}")).await;
        assert_eq!(
            after,
            json!(["family", BASE, add, remove]),
            "{method} {path}"
        );
    }
}

#[laravel::test(app = create)]
async fn changes_are_recorded_in_git(app: Application) {
    change(&app, MOM, "PUT", "/users/mom/packages/kdePackages.kdenlive").await;
    let repo = app.resolve::<homelab_state_core::StateRepo>().await;
    let changed = git(repo.path(), &["show", "--format=", "--name-only", "HEAD"]);
    assert_eq!(changed.trim(), "data/apps.json");
    let author = git(repo.path(), &["log", "-1", "--format=%an <%ae>|%cn <%ce>"]);
    assert_eq!(
        author.trim(),
        "Mom <mom@family.com>|app-store <control-plane@family.com>"
    );
    let commit = last_commit(&app).await;
    for line in [
        "Initiated-By: mom",
        "Target-Entity: user:mom",
        "Change-Summary: Install kdePackages.kdenlive",
        "Origin-Host: app-store.family.com",
        "Client-Device: Firefox on Linux",
        "Client-IP: 203.0.113.9",
        concat!("App-Version: ", env!("CARGO_PKG_VERSION")),
    ] {
        assert!(
            commit.lines().any(|found| found == line),
            "{line} in {commit}"
        );
    }
}

#[laravel::test(app = create)]
async fn users_without_an_entry_get_one_with_their_first_change(app: Application) {
    let brother = sign_in(&app, BROTHER);
    let before = head(&app).await;
    // He has VLC from the profile already, and never had GIMP.
    for (method, path) in [("PUT", "vlc"), ("DELETE", "gimp")] {
        let path = format!("/users/brother/packages/{path}");
        let response = brother.send(method, &path, json!({})).await;
        response.assert_redirect();
    }
    assert_eq!(head(&app).await, before);
    assert!(!state(&app).await.apps.users.contains_key(&id("brother")));

    let after = change(&app, BROTHER, "DELETE", "/users/brother/packages/vlc").await;
    assert_eq!(after, json!(["family", BASE, [], ["vlc"]]));
}

#[laravel::test(app = create)]
async fn users_cannot_change_the_apps_of_others(app: Application) {
    let mom = sign_in(&app, MOM);
    let before = head(&app).await;
    for (method, path) in [
        ("PUT", "/users/brother/packages/gimp"),
        ("DELETE", "/users/brother/packages/vlc"),
        ("POST", "/users/brother/packages/vlc/reset"),
        ("POST", "/users/brother/reset"),
        // Says nothing about who exists.
        ("PUT", "/users/nobody/packages/gimp"),
    ] {
        let response = mom.send(method, path, json!({})).await;
        assert_eq!(response.status(), 403, "{method} {path}");
    }
    assert_eq!(head(&app).await, before);
}

#[laravel::test(app = create)]
async fn admins_can_change_the_apps_of_others(app: Application) {
    let after = change(&app, ADMIN, "PUT", "/users/brother/packages/gimp").await;
    assert_eq!(after, json!(["family", BASE, ["gimp"], []]));
    let commit = last_commit(&app).await;
    assert!(commit.contains("Initiated-By: stefan"));
    assert!(commit.contains("Target-Entity: user:brother"));
    assert!(commit.contains("Change-Summary: Install gimp for Brother"));
}

#[laravel::test(app = create)]
async fn only_admins_can_install_what_the_catalog_does_not_list(app: Application) {
    let mom = sign_in(&app, MOM);
    let before = head(&app).await;
    // Git is in Nixpkgs, but not a desktop app.
    for package in ["git", "python3Packages.numpy"] {
        let path = format!("/users/mom/packages/{package}");
        mom.send("PUT", &path, json!({})).await.assert_status(403);
    }
    assert_eq!(head(&app).await, before);

    let path = "/users/mom/packages/python3Packages.numpy";
    let after = change(&app, ADMIN, "PUT", path).await;
    assert_eq!(after[2], json!(["gimp", "python3Packages.numpy"]));
    // She can remove what an admin installed.
    let after = change(&app, MOM, "DELETE", path).await;
    assert_eq!(after[2], json!(["gimp"]));
}

/// The catalog does not list Git, but the profile contains it.
#[laravel::test(app = create)]
async fn anything_from_the_profile_can_come_back(app: Application) {
    edit(&app, |state| {
        let family = state.apps.profiles.get_mut(&id("family")).unwrap();
        family.packages.insert(package("git"));
    })
    .await;
    let path = "/users/brother/packages/git";
    assert_eq!(
        change(&app, BROTHER, "DELETE", path).await[3],
        json!(["git"])
    );
    assert_eq!(change(&app, BROTHER, "PUT", path).await[3], json!([]));
}

#[laravel::test(app = create)]
async fn package_names_are_checked(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let before = head(&app).await;
    for name in [
        "a..b",
        ".git",
        "git.",
        "a%20b",
        "$(id)",
        "a%2Fb",
        "caf%C3%A9",
    ] {
        let path = format!("/users/stefan/packages/{name}");
        let response = admin.send("PUT", &path, json!({})).await;
        assert_eq!(response.status(), 422, "{name}");
        assert_ne!(failure(&response)["message"], "");
    }
    assert_eq!(head(&app).await, before);
}
