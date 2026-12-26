use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Id;

/// `data/settings.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsFile {
    pub schema_version: u32,
    pub default_profile: Id,
    pub profiles: BTreeMap<Id, SettingsProfile>,
    pub users: BTreeMap<Id, SettingsUser>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsProfile {
    pub display_name: String,
    pub values: SettingsValues,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsUser {
    pub profile: Id,
    pub base: SettingsValues,
    pub overrides: SettingsOverrides,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsValues {
    pub theme: Theme,
    pub ui_scale: f64,
    pub browser: Browser,
    pub language: String,
    pub keyboard_layout: String,
    pub timezone: String,
}

/// Sparse overrides. A cleared override is omitted, never written as `null`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<Browser>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_layout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Browser {
    Firefox,
    Chromium,
    Brave,
}

/// The name of one settings field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKey {
    Theme,
    UiScale,
    Browser,
    Language,
    KeyboardLayout,
    Timezone,
}

impl SettingKey {
    pub const ALL: [Self; 6] = [
        Self::Theme,
        Self::UiScale,
        Self::Browser,
        Self::Language,
        Self::KeyboardLayout,
        Self::Timezone,
    ];
}

/// One settings field together with a correctly typed value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "key", content = "value", rename_all = "snake_case")]
pub enum SettingValue {
    Theme(Theme),
    UiScale(f64),
    Browser(Browser),
    Language(String),
    KeyboardLayout(String),
    Timezone(String),
}

impl SettingValue {
    #[must_use]
    pub const fn key(&self) -> SettingKey {
        match self {
            Self::Theme(_) => SettingKey::Theme,
            Self::UiScale(_) => SettingKey::UiScale,
            Self::Browser(_) => SettingKey::Browser,
            Self::Language(_) => SettingKey::Language,
            Self::KeyboardLayout(_) => SettingKey::KeyboardLayout,
            Self::Timezone(_) => SettingKey::Timezone,
        }
    }
}

impl SettingsValues {
    #[must_use]
    pub fn get(&self, key: SettingKey) -> SettingValue {
        match key {
            SettingKey::Theme => SettingValue::Theme(self.theme),
            SettingKey::UiScale => SettingValue::UiScale(self.ui_scale),
            SettingKey::Browser => SettingValue::Browser(self.browser),
            SettingKey::Language => SettingValue::Language(self.language.clone()),
            SettingKey::KeyboardLayout => {
                SettingValue::KeyboardLayout(self.keyboard_layout.clone())
            }
            SettingKey::Timezone => SettingValue::Timezone(self.timezone.clone()),
        }
    }

    pub fn set(&mut self, value: SettingValue) {
        match value {
            SettingValue::Theme(v) => self.theme = v,
            SettingValue::UiScale(v) => self.ui_scale = v,
            SettingValue::Browser(v) => self.browser = v,
            SettingValue::Language(v) => self.language = v,
            SettingValue::KeyboardLayout(v) => self.keyboard_layout = v,
            SettingValue::Timezone(v) => self.timezone = v,
        }
    }
}

impl SettingsOverrides {
    pub fn get(&self, key: SettingKey) -> Option<SettingValue> {
        match key {
            SettingKey::Theme => self.theme.map(SettingValue::Theme),
            SettingKey::UiScale => self.ui_scale.map(SettingValue::UiScale),
            SettingKey::Browser => self.browser.map(SettingValue::Browser),
            SettingKey::Language => self.language.clone().map(SettingValue::Language),
            SettingKey::KeyboardLayout => self
                .keyboard_layout
                .clone()
                .map(SettingValue::KeyboardLayout),
            SettingKey::Timezone => self.timezone.clone().map(SettingValue::Timezone),
        }
    }

    pub fn set(&mut self, value: SettingValue) {
        match value {
            SettingValue::Theme(v) => self.theme = Some(v),
            SettingValue::UiScale(v) => self.ui_scale = Some(v),
            SettingValue::Browser(v) => self.browser = Some(v),
            SettingValue::Language(v) => self.language = Some(v),
            SettingValue::KeyboardLayout(v) => self.keyboard_layout = Some(v),
            SettingValue::Timezone(v) => self.timezone = Some(v),
        }
    }

    pub fn clear(&mut self, key: SettingKey) {
        match key {
            SettingKey::Theme => self.theme = None,
            SettingKey::UiScale => self.ui_scale = None,
            SettingKey::Browser => self.browser = None,
            SettingKey::Language => self.language = None,
            SettingKey::KeyboardLayout => self.keyboard_layout = None,
            SettingKey::Timezone => self.timezone = None,
        }
    }
}
