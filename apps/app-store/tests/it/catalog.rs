//! The shelf and the search.

use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

#[laravel::test(app = create)]
async fn the_shelf_comes_with_what_the_user_has(app: Application) {
    let page = props(&sign_in(&app, MOM).get("/").await);
    assert_eq!(page["subject"]["id"], "mom");
    assert_eq!(page["profile"], "Family Essentials");
    assert_eq!(
        page["apps"],
        json!({
            "base_packages": ["firefox", "libreoffice", "vlc"],
            "add": ["gimp"],
            "remove": [],
        })
    );
    let shelf = page["shelf"].as_array().unwrap();
    assert!(shelf.len() >= 20);
    for app in shelf {
        for field in ["attr", "name", "description", "category", "icon"] {
            assert_ne!(app[field].as_str().unwrap(), "");
        }
    }
    assert_eq!(page["others"], json!([]));
    assert_eq!(page.get("users"), None);
}

#[laravel::test(app = create)]
async fn apps_outside_the_shelf_are_listed_too(app: Application) {
    let page = props(&sign_in(&app, ADMIN).get("/").await);
    let others = page["others"].as_array().unwrap();
    let attrs: Vec<_> = others.iter().map(|other| &other["attr"]).collect();
    assert_eq!(attrs, ["alacritty", "git"]);
    assert_eq!(others[0]["details"]["name"], "Alacritty");
    // Not a desktop app.
    assert_eq!(others[1]["details"], Value::Null);
}

#[laravel::test(app = create)]
async fn only_admins_can_look_at_somebody_else(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let page = props(&admin.get("/?user=mom").await);
    assert_eq!(page["subject"]["display_name"], "Mom");
    assert_eq!(page["users"].as_array().unwrap().len(), 4);
    admin.get("/?user=nobody").await.assert_not_found();

    let mom = sign_in(&app, MOM);
    mom.get("/?user=mom").await.assert_ok();
    mom.get("/?user=stefan").await.assert_forbidden();
}

#[laravel::test(app = create)]
async fn everybody_can_search_all_desktop_apps(app: Application) {
    let mom = sign_in(&app, MOM);
    let search = async |query: &str| -> Vec<String> {
        let response = mom.get(&format!("/search{query}")).await;
        response.assert_ok();
        let found: Vec<Value> = serde_json::from_str(&response.text()).unwrap();
        let attrs = found.iter().map(|app| app["attr"].as_str().unwrap());
        attrs.map(str::to_owned).collect()
    };
    assert_eq!(search("?q=flashcards").await, ["anki"]);
    assert!(search("").await.contains(&"blender".to_owned()));
    // Not a desktop app.
    assert_eq!(search("?q=htop").await, [""; 0]);
}
