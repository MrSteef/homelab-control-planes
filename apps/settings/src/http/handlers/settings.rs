//! My Settings.

use homelab_state_core::{
    EntityKey, StateRepo,
    model::{SettingKey, SettingsOverrides},
};
use homelab_web::{
    Body, Current, error,
    input::{parse_id, user_options},
    saved,
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::Deserialize;
use serde_json::json;

use super::ForUser;

pub async fn show(current: Current, query: Query<ForUser>) -> laravel::Result<Page> {
    let requested = query.user.as_deref().map(parse_id).transpose()?;
    let (id, user) = current.subject(requested)?;
    let file = &current.state().settings;
    let entry = file.resolve_user(&id).map_err(error::state)?;
    let profile = file.profiles.get(&entry.profile);
    Ok(inertia::render(
        "Settings",
        props! {
            subject => json!({ "id": id, "display_name": user.display_name }),
            profile => profile.map(|profile| &profile.display_name),
            base => &entry.base,
            overrides => &entry.overrides,
            etag => current.etag(EntityKey::SettingsUser(id))?,
            if current.user.is_admin() {
                users => user_options(current.state()),
            }
        },
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    etag: String,
    /// All overrides after the change. A key that is left out follows the
    /// profile again.
    overrides: SettingsOverrides,
}

pub async fn update(
    current: Current,
    repo: Inject<StateRepo>,
    Params(user): Params<String>,
    Body(input): Body<Update>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&user)?;
    let whose = current.describe(&id, current.may_manage(&id)?, "settings");
    let entity = EntityKey::SettingsUser(id.clone());
    let mutation = current
        .change(&repo, entity, input.etag, "Settings", move |state, meta| {
            let before = state.settings.resolve_user(&id)?.overrides;
            let changed: Vec<String> = SettingKey::ALL
                .into_iter()
                .filter(|key| before.get(*key) != input.overrides.get(*key))
                .map(setting_name)
                .map(str::to_owned)
                .collect();
            if !changed.is_empty() {
                state.settings.materialize_user(&id)?.overrides = input.overrides;
                meta.summary = format!("Change {whose}: {}", changed.join(", "));
            }
            Ok(())
        })
        .await?;
    saved(&mutation, "Settings saved.")
}

pub const fn setting_name(key: SettingKey) -> &'static str {
    match key {
        SettingKey::Theme => "theme",
        SettingKey::UiScale => "text size",
        SettingKey::Browser => "browser",
        SettingKey::Language => "language",
        SettingKey::KeyboardLayout => "keyboard layout",
        SettingKey::Timezone => "time zone",
    }
}
