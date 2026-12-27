use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Id;

/// `data/access.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessFile {
    pub schema_version: u32,
    pub groups: BTreeMap<Id, Group>,
    pub users: BTreeMap<Id, User>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub display_name: String,
    pub shared_nas: bool,
    pub shared_ai_index: bool,
    pub home_sensors_mcp: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub display_name: String,
    pub email: String,
    pub role: UserRole,
    pub enabled: bool,
    pub groups: Vec<Id>,
    pub features: Features,
    pub shared_nas_access: BTreeMap<Id, NasAccess>,
    /// `git_app` project ID to the roles this user holds in that project.
    pub ecosystem_roles: BTreeMap<Id, Vec<Id>>,
    pub inboxes: Vec<Inbox>,
}

impl User {
    #[must_use]
    pub fn is_active_admin(&self) -> bool {
        self.enabled && self.role == UserRole::Admin
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    Admin,
    User,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent flag per feature, as documented in SCHEMAS.md"
)]
pub struct Features {
    pub nas: bool,
    pub web_desktop: bool,
    pub chromebook: bool,
    /// Remote VS Code / web IDE at `code.<canonical_zone>`.
    pub code: bool,
    pub ai_chat: bool,
    pub ai_personal_index: bool,
    pub ai_shared_index: bool,
    pub email_sync: bool,
    pub photos: bool,
    pub vaultwarden: bool,
    pub projects: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NasAccess {
    ReadOnly,
    ReadWrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inbox {
    pub id: Id,
    pub label: String,
    pub address: String,
    pub enabled: bool,
    pub provider: InboxProvider,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InboxProvider {
    ProtonBridge,
    Gmail,
    Outlook,
    Imap {
        host: String,
        port: u16,
        username: String,
    },
}
