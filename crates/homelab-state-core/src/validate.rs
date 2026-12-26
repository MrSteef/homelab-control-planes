//! Every invariant from `docs/SCHEMAS.md` that the types cannot express.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use crate::{
    model::{
        CoreService, DeviceRole, DomainSet, Id, Project, ProjectKind, SCHEMA_VERSION,
        SettingsOverrides, SettingsValues, User, is_fqdn,
    },
    state::HomelabState,
};

/// Which invariant was violated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    SchemaVersion,
    ReservedId,
    InvalidDomain,
    RepeatedDomain,
    DomainOutsideZones,
    CloudflareSubdomainDepth,
    DuplicateHostname,
    MissingService,
    SingleServer,
    TunnelId,
    OutOfRange,
    InvalidEmail,
    DuplicateEmail,
    NoActiveAdmin,
    FeatureDependency,
    UnknownGroup,
    UnknownUser,
    NasAccess,
    EcosystemRole,
    DuplicateInbox,
    UnknownProfile,
    InvalidSetting,
    PackageOverlap,
    OwnerWithoutProjects,
    MailServiceWithoutEmailSync,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// Dotted path, e.g. `access.users.mom.email`.
    pub path: String,
    pub message: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// All violations found in one pass; never empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationErrors(pub Vec<Violation>);

impl ValidationErrors {
    #[must_use]
    pub fn has(&self, rule: Rule) -> bool {
        self.0.iter().any(|violation| violation.rule == rule)
    }
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, violation) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str("; ")?;
            }
            violation.fmt(f)?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

impl HomelabState {
    /// Checks every single-file and cross-file invariant.
    ///
    /// Settings and app entries of deleted users are not violations; see
    /// [`crate::orphans`].
    ///
    /// # Errors
    ///
    /// Every violation found, not just the first.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut validator = Validator {
            state: self,
            violations: Vec::new(),
        };
        validator.schema_versions();
        validator.system();
        validator.access();
        validator.settings();
        validator.apps();
        validator.projects();
        validator.hostnames();
        if validator.violations.is_empty() {
            Ok(())
        } else {
            Err(ValidationErrors(validator.violations))
        }
    }
}

struct Validator<'a> {
    state: &'a HomelabState,
    violations: Vec<Violation>,
}

impl Validator<'_> {
    fn fail(&mut self, rule: Rule, path: impl Into<String>, message: impl Into<String>) {
        self.violations.push(Violation {
            rule,
            path: path.into(),
            message: message.into(),
        });
    }

    fn check(&mut self, ok: bool, rule: Rule, path: impl Into<String>, message: &str) {
        if !ok {
            self.fail(rule, path, message);
        }
    }

    fn schema_versions(&mut self) {
        let state = self.state;
        for (file, version) in [
            ("system", state.system.schema_version),
            ("access", state.access.schema_version),
            ("settings", state.settings.schema_version),
            ("apps", state.apps.schema_version),
            ("projects", state.projects.schema_version),
        ] {
            self.check(
                version == SCHEMA_VERSION,
                Rule::SchemaVersion,
                format!("{file}.schema_version"),
                "unsupported schema version",
            );
        }
    }

    fn not_reserved(&mut self, id: &Id, path: &str) {
        if id.is_reserved() {
            self.fail(Rule::ReservedId, path, format!("{id:?} is reserved"));
        }
    }

    /// Syntax and uniqueness within one set.
    fn domain_syntax(&mut self, set: &DomainSet, path: &str) {
        let mut seen = BTreeSet::new();
        for host in set.iter() {
            if !is_fqdn(host) {
                self.fail(
                    Rule::InvalidDomain,
                    path,
                    format!("{host:?} is not a lowercase FQDN"),
                );
            }
            if !seen.insert(host) {
                self.fail(
                    Rule::RepeatedDomain,
                    path,
                    format!("{host} is listed twice"),
                );
            }
        }
    }

    fn served_domains(&mut self, set: &DomainSet, via_cloudflare: bool, path: &str) {
        self.domain_syntax(set, path);
        for host in set.iter() {
            let Some(zone) = self.state.system.domains.zones.zone_for(host) else {
                self.fail(
                    Rule::DomainOutsideZones,
                    path,
                    format!("{host} is not in any configured zone"),
                );
                continue;
            };
            let below_first_level =
                host.split('.').count() > zone.split('.').count().saturating_add(1);
            if via_cloudflare && below_first_level {
                self.fail(
                    Rule::CloudflareSubdomainDepth,
                    path,
                    format!("{host} is more than one level below {zone}, which Cloudflare's free certificate does not cover"),
                );
            }
        }
    }

    fn system(&mut self) {
        let system = &self.state.system;
        self.domain_syntax(&system.domains.zones, "system.domains.zones");
        for service in CoreService::ALL {
            let path = format!("system.domains.services.{service}");
            match system.service(service) {
                Some(domains) => {
                    self.served_domains(domains, !service.is_internal_only(), &path);
                }
                None => self.fail(Rule::MissingService, path, "service is missing"),
            }
        }

        self.check(
            is_fqdn(&system.auth.cloudflare_team_domain),
            Rule::InvalidDomain,
            "system.auth.cloudflare_team_domain",
            "not a lowercase FQDN",
        );
        let tunnel_id = &system.auth.cloudflare_tunnel_id;
        let is_uuid_v4 = uuid::Uuid::try_parse(tunnel_id).is_ok_and(|id| {
            id.get_version() == Some(uuid::Version::Random)
                && id.get_variant() == uuid::Variant::RFC4122
                && id.hyphenated().to_string() == *tunnel_id
        });
        self.check(
            is_uuid_v4,
            Rule::TunnelId,
            "system.auth.cloudflare_tunnel_id",
            "not a lowercase hyphenated UUID v4",
        );

        let maintenance = &system.maintenance;
        for (path, value, minimum) in [
            (
                "auth.inactive_seat_reclaim_days",
                system.auth.inactive_seat_reclaim_days,
                7,
            ),
            (
                "maintenance.vault_zip_max_age_days",
                maintenance.vault_zip_max_age_days,
                1,
            ),
            (
                "maintenance.ai_idle_index_delay_seconds",
                maintenance.ai_idle_index_delay_seconds,
                1,
            ),
            (
                "maintenance.nix_gc_older_than_days",
                maintenance.nix_gc_older_than_days,
                1,
            ),
            (
                "maintenance.presence_history_retention_days",
                maintenance.presence_history_retention_days.unwrap_or(1),
                1,
            ),
        ] {
            if value < minimum {
                self.fail(
                    Rule::OutOfRange,
                    format!("system.{path}"),
                    format!("must be at least {minimum}"),
                );
            }
        }

        let servers = system
            .devices
            .values()
            .filter(|device| matches!(device.role, DeviceRole::Server { .. }))
            .count();
        if servers != 1 {
            self.fail(
                Rule::SingleServer,
                "system.devices",
                format!("exactly one device must have role \"server\", found {servers}"),
            );
        }
    }

    fn access(&mut self) {
        let access = &self.state.access;
        for id in access.groups.keys() {
            self.not_reserved(id, &format!("access.groups.{id}"));
        }
        self.check(
            access.users.values().any(User::is_active_admin),
            Rule::NoActiveAdmin,
            "access.users",
            "at least one enabled admin is required",
        );

        let mut emails: BTreeMap<&str, &Id> = BTreeMap::new();
        for (id, user) in &access.users {
            let path = format!("access.users.{id}");
            self.not_reserved(id, &path);

            self.check(
                is_email(&user.email),
                Rule::InvalidEmail,
                format!("{path}.email"),
                "not a lowercase email address",
            );
            if let Some(other) = emails.insert(&user.email, id) {
                self.fail(
                    Rule::DuplicateEmail,
                    format!("{path}.email"),
                    format!("already used by {other}"),
                );
            }

            let features = &user.features;
            for (name, enabled) in [
                ("ai_personal_index", features.ai_personal_index),
                ("ai_shared_index", features.ai_shared_index),
            ] {
                self.check(
                    !enabled || features.ai_chat,
                    Rule::FeatureDependency,
                    format!("{path}.features.{name}"),
                    "requires ai_chat",
                );
            }

            self.known_groups(&user.groups, &format!("{path}.groups"));
            for group in user.shared_nas_access.keys() {
                let shared = access.groups.get(group).is_some_and(|g| g.shared_nas);
                self.check(
                    shared && user.groups.contains(group),
                    Rule::NasAccess,
                    format!("{path}.shared_nas_access.{group}"),
                    "must be one of the user's groups and have shared_nas enabled",
                );
            }

            for (project_id, roles) in &user.ecosystem_roles {
                let path = format!("{path}.ecosystem_roles.{project_id}");
                let project = self.state.projects.projects.get(project_id);
                let Some(Project {
                    kind:
                        ProjectKind::GitApp {
                            ecosystem_roles, ..
                        },
                    ..
                }) = project
                else {
                    self.fail(Rule::EcosystemRole, path, "not an existing git_app project");
                    continue;
                };
                for role in roles {
                    if !ecosystem_roles.contains(role) {
                        self.fail(
                            Rule::EcosystemRole,
                            &path,
                            format!("role {role} is not declared by the project"),
                        );
                    }
                }
            }

            let mut inboxes = BTreeSet::new();
            for inbox in &user.inboxes {
                if !inboxes.insert(&inbox.id) {
                    self.fail(
                        Rule::DuplicateInbox,
                        format!("{path}.inboxes"),
                        format!("inbox ID {} is used twice", inbox.id),
                    );
                }
            }
        }
    }

    fn known_groups(&mut self, groups: &[Id], path: &str) {
        for group in groups {
            if !self.state.access.groups.contains_key(group) {
                self.fail(
                    Rule::UnknownGroup,
                    path,
                    format!("group {group} does not exist"),
                );
            }
        }
    }

    fn known_users(&mut self, users: &[Id], path: &str) {
        for user in users {
            if !self.state.access.users.contains_key(user) {
                self.fail(
                    Rule::UnknownUser,
                    path,
                    format!("user {user} does not exist"),
                );
            }
        }
    }

    fn known_profile(&mut self, exists: bool, profile: &Id, path: String) {
        if !exists {
            self.fail(
                Rule::UnknownProfile,
                path,
                format!("profile {profile} does not exist"),
            );
        }
    }

    fn settings(&mut self) {
        let settings = &self.state.settings;
        self.known_profile(
            settings.profiles.contains_key(&settings.default_profile),
            &settings.default_profile,
            "settings.default_profile".into(),
        );
        for (id, profile) in &settings.profiles {
            self.setting_values(&profile.values, &format!("settings.profiles.{id}.values"));
        }
        for (id, user) in &settings.users {
            let path = format!("settings.users.{id}");
            self.known_profile(
                settings.profiles.contains_key(&user.profile),
                &user.profile,
                format!("{path}.profile"),
            );
            self.setting_values(&user.base, &format!("{path}.base"));
            let SettingsOverrides {
                theme: _,
                ui_scale,
                browser: _,
                language,
                keyboard_layout,
                timezone,
            } = &user.overrides;
            self.setting_fields(
                *ui_scale,
                language.as_deref(),
                keyboard_layout.as_deref(),
                timezone.as_deref(),
                &format!("{path}.overrides"),
            );
        }
    }

    fn setting_values(&mut self, values: &SettingsValues, path: &str) {
        self.setting_fields(
            Some(values.ui_scale),
            Some(&values.language),
            Some(&values.keyboard_layout),
            Some(&values.timezone),
            path,
        );
    }

    fn setting_fields(
        &mut self,
        ui_scale: Option<f64>,
        language: Option<&str>,
        keyboard_layout: Option<&str>,
        timezone: Option<&str>,
        path: &str,
    ) {
        self.check(
            ui_scale.is_none_or(is_ui_scale),
            Rule::InvalidSetting,
            format!("{path}.ui_scale"),
            "must be between 0.75 and 2.0 in steps of 0.05",
        );
        self.check(
            language.is_none_or(is_locale),
            Rule::InvalidSetting,
            format!("{path}.language"),
            "must be a locale such as en_US",
        );
        self.check(
            keyboard_layout.is_none_or(is_keyboard_layout),
            Rule::InvalidSetting,
            format!("{path}.keyboard_layout"),
            "must be an XKB layout such as us or us-intl",
        );
        self.check(
            timezone.is_none_or(|tz| tz.parse::<chrono_tz::Tz>().is_ok()),
            Rule::InvalidSetting,
            format!("{path}.timezone"),
            "must be an IANA timezone",
        );
    }

    fn apps(&mut self) {
        let apps = &self.state.apps;
        self.known_profile(
            apps.profiles.contains_key(&apps.default_profile),
            &apps.default_profile,
            "apps.default_profile".into(),
        );
        for (id, user) in &apps.users {
            let path = format!("apps.users.{id}");
            self.known_profile(
                apps.profiles.contains_key(&user.profile),
                &user.profile,
                format!("{path}.profile"),
            );
            self.check(
                user.add.is_disjoint(&user.remove),
                Rule::PackageOverlap,
                format!("{path}.add"),
                "a package cannot be in both add and remove",
            );
            self.check(
                user.add.is_disjoint(&user.base_packages),
                Rule::PackageOverlap,
                format!("{path}.add"),
                "a package in base_packages cannot also be in add",
            );
            self.check(
                user.remove.is_subset(&user.base_packages),
                Rule::PackageOverlap,
                format!("{path}.remove"),
                "only packages in base_packages can be removed",
            );
        }
    }

    fn projects(&mut self) {
        let access = &self.state.access;
        for (id, project) in &self.state.projects.projects {
            let path = format!("projects.projects.{id}");
            self.not_reserved(id, &path);

            match access.users.get(&project.owner) {
                None => self.known_users(
                    std::slice::from_ref(&project.owner),
                    &format!("{path}.owner"),
                ),
                Some(owner) => self.check(
                    owner.features.projects,
                    Rule::OwnerWithoutProjects,
                    format!("{path}.owner"),
                    "owner does not have the projects feature",
                ),
            }

            if let ProjectKind::GitApp {
                internal_bindings, ..
            } = &project.kind
                && let Some(user_id) = &internal_bindings.mail_service
            {
                let path = format!("{path}.internal_bindings.mail_service");
                match access.users.get(user_id) {
                    None => self.known_users(std::slice::from_ref(user_id), &path),
                    Some(user) => self.check(
                        user.features.email_sync,
                        Rule::MailServiceWithoutEmailSync,
                        path,
                        "user does not have the email_sync feature",
                    ),
                }
            }

            for env in project.configured_environments() {
                let path = format!("{path}.{}", env.name.as_str());
                self.served_domains(
                    env.domains,
                    env.exposure.is_cloudflare(),
                    &format!("{path}.domains"),
                );
                let (groups, users) = env.exposure.allowed();
                self.known_groups(groups, &format!("{path}.exposure.allowed_groups"));
                self.known_users(users, &format!("{path}.exposure.allowed_users"));
            }
        }
    }

    /// Global uniqueness across core services and all configured environments,
    /// disabled ones included.
    fn hostnames(&mut self) {
        let mut sets: Vec<(String, &DomainSet)> = Vec::new();
        for (service, domains) in &self.state.system.domains.services {
            sets.push((format!("system.domains.services.{service}"), domains));
        }
        for (id, project) in &self.state.projects.projects {
            for env in project.configured_environments() {
                sets.push((
                    format!("projects.projects.{id}.{}.domains", env.name.as_str()),
                    env.domains,
                ));
            }
        }
        let mut owners: BTreeMap<&str, &str> = BTreeMap::new();
        for (path, domains) in &sets {
            for host in domains.iter() {
                match owners.get(host) {
                    // Repeats within one set are reported by `domain_syntax`.
                    Some(owner) if owner != path => self.fail(
                        Rule::DuplicateHostname,
                        path.clone(),
                        format!("{host} is already used by {owner}"),
                    ),
                    Some(_) => {}
                    None => {
                        owners.insert(host, path);
                    }
                }
            }
        }
    }
}

fn is_email(email: &str) -> bool {
    let parts = email.split_once('@');
    parts.is_some_and(|(local, domain)| !local.is_empty() && is_fqdn(domain))
        && !email.chars().any(|c| {
            c.is_uppercase() || c.is_whitespace() || c.is_control() || matches!(c, '<' | '>')
        })
}

fn is_ui_scale(scale: f64) -> bool {
    let percent = (scale * 100.0).round();
    // The second check rejects values such as 1.1000000000000001, which would
    // otherwise be written to disk verbatim.
    (75.0..=200.0).contains(&percent)
        && (percent / 100.0).to_bits() == scale.to_bits()
        && percent % 5.0 == 0.0
}

fn is_locale(locale: &str) -> bool {
    locale.split_once('_').is_some_and(|(language, region)| {
        (2..=3).contains(&language.len())
            && language.bytes().all(|b| b.is_ascii_lowercase())
            && region.len() == 2
            && region.bytes().all(|b| b.is_ascii_uppercase())
    })
}

fn is_keyboard_layout(layout: &str) -> bool {
    !layout.is_empty()
        && layout
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_scale_accepts_exactly_the_documented_steps() {
        for step in 15..=40 {
            assert!(is_ui_scale(f64::from(step * 5) / 100.0), "{step}");
        }
        for bad in [0.7, 0.74, 2.05, 1.12, 1.1 + 1e-15, f64::NAN] {
            assert!(!is_ui_scale(bad), "{bad}");
        }
    }

    #[test]
    fn locale_layout_and_email_syntax() {
        assert!(is_locale("en_US") && is_locale("nl_NL"));
        assert!(!is_locale("en") && !is_locale("en-US") && !is_locale("EN_us"));
        assert!(is_keyboard_layout("us-intl") && !is_keyboard_layout("us intl"));
        assert!(is_email("mom@family.com"));
        for bad in [
            "Mom@family.com",
            "mom",
            "@family.com",
            "a@b",
            "a b@family.com",
        ] {
            assert!(!is_email(bad), "{bad}");
        }
    }
}
