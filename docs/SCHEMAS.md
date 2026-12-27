# `homelab-state` JSON Schema Specification

**Schema Version:** `1`
**Repository Path:** `homelab-state/data/{system,access,settings,apps,projects}.json`

This document is the authoritative contract shared between `homelab-core` (NixOS) and `homelab-control-planes` (`settings`, `app-store`, `projects`, `presence`). All readers and writers MUST adhere strictly to these types, invariants, and resolution rules.

---

## 1. Global Conventions & Invariants

### 1.1 Single-Writer Ownership
| File | Authoritative Writer | Readers |
| :--- | :--- | :--- |
| `data/system.json` | `settings` | `settings`, `app-store`, `projects`, `presence`, `homelab-core` |
| `data/access.json` | `settings` | `settings`, `app-store`, `projects`, `presence`, `homelab-core` |
| `data/settings.json` | `settings` | `settings`, `homelab-core` |
| `data/apps.json` | `app-store` | `app-store`, `settings`, `homelab-core` |
| `data/projects.json` | `projects` | `projects`, `settings`, `presence`, `homelab-core` |

### 1.2 Shared Primitives
- **`Id` (`string`):** Lowercase ASCII slug matching `^[a-z][a-z0-9-]{0,31}$`. Reserved identifiers (`root`, `admin`, `default`, `system`, `shared`, `users`, `projects`, `all`) MUST be rejected for `user_id`, `group_id`, and `project_id`.
- **`DomainSet` (`object`):**
  ```json
  { "canonical": "ai.family.com", "additional": ["ai.me.com"] }

```

* `canonical`: valid lowercase FQDN (used for OIDC issuers, links, redirects, and default hostnames).
* `additional`: array of unique lowercase FQDNs not equal to `canonical` (may be empty).
* **Zone membership:** Every domain MUST match or be a subdomain of a zone in `system.json -> domains.zones`.
* **Cloudflare Free SSL rule:** Any domain served via Cloudflare MUST be at most a 1st-level subdomain of its zone (e.g., `mail-guard.family.com` is valid; `staging.mail-guard.family.com` MUST be rejected).
* **Global uniqueness:** Across `system.json -> domains.services` and all `Disabled` and `Enabled` project environments in `projects.json`, every hostname MUST be globally unique. (`Disabled` environments reserve their domains so re-enabling cannot collide.)
* **`schema_version` (`integer`):** Required on every file, currently `1`. Reject unknown versions on load.

### 1.3 Formatting & Secrets Hygiene

* Writers MUST serialize deterministically: 2-space indentation, alphabetically sorted object keys, single trailing newline (`\n`).
* Zero plaintext secrets in `data/*.json`. Secrets live strictly in `secrets/secrets.yaml` (`sops-nix`).

### 1.4 Cross-Process Concurrency (`RwLock` + Per-Entity ETag)

All binaries synchronize on `.homelab-state.lock` (outside `.git/`) using OS `flock`:

* **Read (`LOCK_SH`):** Concurrent readers load consistent snapshots from disk.
* **Write (`LOCK_EX`):** Acquires exclusive lock, re-reads all 5 JSON files fresh from disk, verifies entity-level ETag (for full-form edits only; atomic delta actions do not fail on unrelated commits), applies mutation, runs full cross-file validation, writes via temp file + atomic `rename`, creates the Git commit, and releases `LOCK_EX`.

---

## 2. `data/system.json`

Cluster domains, Cloudflare metadata, hardware fleet, and maintenance thresholds.

### 2.1 Rust Tagged Enum

```rust
#[serde(tag = "role", rename_all = "snake_case")]
pub enum DeviceRole {
    Server      { lan_ip: Ipv4Addr },
    Workstation { lan_ip: Option<Ipv4Addr> },
    Chromebook,
}

```

### 2.2 Example

```json
{
  "schema_version": 1,
  "domains": {
    "zones": {
      "canonical": "family.com",
      "additional": ["me.com", "stefanveltmaat.com"]
    },
    "services": {
      "settings":  { "canonical": "settings.family.com",  "additional": ["settings.me.com"] },
      "app_store": { "canonical": "app-store.family.com", "additional": [] },
      "ai":        { "canonical": "ai.family.com",        "additional": ["ai.me.com"] },
      "nas":       { "canonical": "nas.family.com",       "additional": [] },
      "photos":    { "canonical": "photos.family.com",    "additional": [] },
      "desktop":   { "canonical": "desktop.family.com",   "additional": [] },
      "code":      { "canonical": "code.family.com",      "additional": [] },
      "identity":  { "canonical": "id.family.com",        "additional": [] },
      "git":       { "canonical": "git.family.com",       "additional": [] },
      "projects":  { "canonical": "projects.family.com",  "additional": [] },
      "vault":     { "canonical": "vault.family.com",     "additional": [] },
      "ntfy":      { "canonical": "ntfy.family.com",      "additional": [] }
    }
  },
  "auth": {
    "cloudflare_team_domain": "your-team.cloudflareaccess.com",
    "cloudflare_tunnel_id": "3f2b8c1e-5d47-4a96-8e0b-7c9d1f6a2b34",
    "inactive_seat_reclaim_days": 60
  },
  "devices": {
    "server": {
      "display_name": "Home Server",
      "tailscale_hostname": "server",
      "role": "server",
      "lan_ip": "192.168.1.50"
    },
    "desktop-nixos": {
      "display_name": "Stefan Desktop",
      "tailscale_hostname": "desktop-nixos",
      "role": "workstation",
      "lan_ip": "192.168.1.51"
    },
    "chromebook-livingroom": {
      "display_name": "Living Room Chromebook",
      "tailscale_hostname": "chromebook-livingroom",
      "role": "chromebook"
    }
  },
  "maintenance": {
    "vault_zip_max_age_days": 45,
    "ai_idle_index_delay_seconds": 120,
    "nix_gc_older_than_days": 30,
    "presence_history_retention_days": null
  }
}

```

### 2.3 Constraints

* Exactly one device MUST have `role == "server"`.
* OIDC issuer is derived strictly as `https://<domains.services.identity.canonical>`.
* `auth.cloudflare_tunnel_id` MUST be a valid UUID v4; tunnel-owned DNS CNAMEs target `<cloudflare_tunnel_id>.cfargotunnel.com`.
* `auth.inactive_seat_reclaim_days >= 7`.
* `maintenance.vault_zip_max_age_days >= 1`, `ai_idle_index_delay_seconds >= 1`, `nix_gc_older_than_days >= 1`.
* `maintenance.presence_history_retention_days`: integer `>= 1`, or `null` to keep history forever. An absent key means the same as `null`. New installations start with `365`; readers MUST NOT assume `365` when the value is missing.
* Services `git`, `vault`, and `ntfy` are internal-only (Split-Horizon LAN + Tailscale; never exposed via Cloudflare Tunnel). All other core services are reachable on both Split-Horizon LAN and Cloudflare Access.

---

## 3. `data/access.json`

Groups, identities, roles, direct per-user feature entitlements (no cascade), NAS group permissions, ecosystem roles, and email inboxes.

### 3.1 Rust Tagged Enum

```rust
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InboxProvider {
    ProtonBridge,
    Gmail,
    Outlook,
    Imap { host: String, port: u16, username: String },
}

```

### 3.2 Example

```json
{
  "schema_version": 1,
  "groups": {
    "family": {
      "display_name": "Family",
      "shared_nas": true,
      "shared_ai_index": true,
      "home_sensors_mcp": true
    },
    "friends": {
      "display_name": "Friends",
      "shared_nas": false,
      "shared_ai_index": false,
      "home_sensors_mcp": false
    }
  },
  "users": {
    "stefan": {
      "display_name": "Stefan",
      "email": "mail@stefanveltmaat.com",
      "role": "admin",
      "enabled": true,
      "groups": ["family"],
      "features": {
        "nas": true,
        "web_desktop": true,
        "chromebook": true,
        "code": true,
        "ai_chat": true,
        "ai_personal_index": true,
        "ai_shared_index": true,
        "email_sync": true,
        "photos": true,
        "vaultwarden": true,
        "projects": true
      },
      "shared_nas_access": {
        "family": "read_write"
      },
      "ecosystem_roles": {},
      "inboxes": [
        {
          "id": "personal",
          "label": "Personal Proton",
          "address": "mail@stefanveltmaat.com",
          "enabled": true,
          "provider": { "type": "proton_bridge" }
        },
        {
          "id": "uni",
          "label": "University",
          "address": "s.veltmaat@student.uni.nl",
          "enabled": true,
          "provider": { "type": "outlook" }
        }
      ]
    }
  }
}

```

### 3.3 Constraints

* `email`: lowercase, globally unique across `users`.
* At least one user MUST satisfy `enabled == true && role == "admin"`.
* `features.code`: Remote VS Code / web IDE access at `code.<canonical_zone>`. Independent of `role`, so non-admins can be granted it too.
* Feature dependencies: `ai_personal_index` and `ai_shared_index` require `ai_chat == true`.
* Every `group_id` in `user.groups` MUST exist in `groups`.
* Every key in `shared_nas_access` MUST exist in `user.groups` and have `groups[g].shared_nas == true`. Allowed values: `"read_only" | "read_write"`.
* Every key in `ecosystem_roles` MUST reference a `git_app` project in `projects.json`, and every role MUST be declared in that project's `ecosystem_roles`.
* Inbox `id` MUST be unique per user. Secret path in `secrets.yaml`: `users.<user_id>.inboxes.<inbox_id>`. Chromebook password hash path: `users.<user_id>.chromebook_password_hash`.
* **Deletion guards:** A group cannot be deleted while referenced by any user or project. A user cannot be deleted while owning any project in `projects.json` (must reassign or delete owned projects first).

---

## 4. `data/settings.json`

Sparse desktop/UI preferences with **named profiles** and the **3-mode cascade**.

### 4.1 Example

```json
{
  "schema_version": 1,
  "default_profile": "family",
  "profiles": {
    "family": {
      "display_name": "Family Standard",
      "values": {
        "theme": "dark",
        "ui_scale": 1.0,
        "browser": "firefox",
        "language": "nl_NL",
        "keyboard_layout": "us",
        "timezone": "Europe/Amsterdam"
      }
    }
  },
  "users": {
    "stefan": {
      "profile": "family",
      "base": {
        "theme": "dark",
        "ui_scale": 1.0,
        "browser": "firefox",
        "language": "nl_NL",
        "keyboard_layout": "us",
        "timezone": "Europe/Amsterdam"
      },
      "overrides": {
        "ui_scale": 1.1,
        "language": "en_US"
      }
    }
  }
}

```

### 4.2 Field Types & Rules

* `theme`: `"light" | "dark" | "system"`
* `ui_scale`: float `0.75..=2.0` (step `0.05`)
* `browser`: `"firefox" | "chromium" | "brave"`
* `language`: locale tag (e.g., `"en_US"`, `"nl_NL"`)
* `keyboard_layout`: XKB layout (e.g., `"us"`, `"us-intl"`, `"nl"`)
* `timezone`: valid IANA timezone (e.g., `"Europe/Amsterdam"`)
* **Sparse resolution:** Users absent from `settings.users` implicitly inherit `profile = default_profile`, `base = profiles[default_profile].values`, `overrides = {}`.
* **Effective value:** `overrides[k]` if present, else `base[k]`. Never serialize `null` inside `overrides`; clearing an override omits the key.
* **3-Mode Cascade** on editing key `k` of profile `P` from `old_val` to `new_val`:
1. `profile_only`: First materialize every active user implicitly on `P` (absent from `settings.users` when `P == default_profile`) with `base = old_profile_values`, `overrides = {}`. Then update `profiles[P].values[k] = new_val`. Trailers: `Target-Entity: settings-profile:<P>`.
2. `sync_base`: Update `profiles[P].values[k] = new_val`, and update `user.base[k] = new_val` for all materialized users with `profile == P` (preserving `overrides`). Trailers: `settings-profile:<P>` + each affected `user:<id>`.
3. `force_sync`: Perform `sync_base` AND remove key `k` from `user.overrides` for all users with `profile == P`. Trailers: `settings-profile:<P>` + each affected `user:<id>`.


* **Profile deletion:** Forbidden if `P == default_profile` or referenced by any user in `settings.users`.

---

## 5. `data/apps.json`

Sparse desktop/Chromebook package state with independent **named profiles** and **3-mode cascade**.

### 5.1 Example

```json
{
  "schema_version": 1,
  "default_profile": "family",
  "profiles": {
    "family": {
      "display_name": "Family Essentials",
      "packages": ["firefox", "libreoffice", "vlc"]
    },
    "developer": {
      "display_name": "Developer Workstation",
      "packages": ["alacritty", "firefox", "git", "vlc", "vscode"]
    }
  },
  "users": {
    "mom": {
      "profile": "family",
      "base_packages": ["firefox", "libreoffice", "vlc"],
      "add": ["gimp"],
      "remove": []
    }
  }
}

```

### 5.2 Resolution & Cascade Rules

* Package names MUST match `^[a-zA-Z0-9_+-]+(\.[a-zA-Z0-9_+-]+)*$`, deduplicated and sorted alphabetically.
* **Disjoint invariant:** `add ∩ remove == ∅`, `add ∩ base_packages == ∅`, and `remove ⊆ base_packages`.
* **Effective set:** `(base_packages ∪ add) \ remove` (or `profiles[default_profile].packages` if omitted from `apps.users`).
* **3-Mode Cascade** when adding/removing `pkg` on profile `P`:
1. `profile_only`: Materialize implicit users on `P` with old `packages` first, then update `profiles[P].packages`.
2. `sync_base`: Update `profiles[P].packages` and `user.base_packages` on `P`, preserving user intent and normalizing (`add \= base_packages`, `remove ∩= base_packages`).
3. `force_sync`: Perform `sync_base` and remove `pkg` from both `user.add` and `user.remove` on `P`.



---

## 6. `data/projects.json`

Multi-user personal projects (`git_app` and `wordpress`) modeled with tagged enums so illegal combinations are unrepresentable.

### 6.1 Rust Tagged Enums

```rust
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProjectKind {
    GitApp {
        repo: RepoConfig,
        staging: GitEnvironment,
        production: GitEnvironment,
        ecosystem_roles: Vec<Id>,
        internal_bindings: InternalBindings,
    },
    WordPress {
        php_version: String,
        staging: WpEnvironment,
        production: WpEnvironment,
        protect_wp_admin: bool,
    },
}

#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RepoConfig {
    ForgejoPrimary { repo: String, github_push_mirror: Option<GithubMirror> },
    GithubPrimary  { repo: String, github: GithubMirror },
}

#[serde(tag = "state", rename_all = "snake_case")]
pub enum GitEnvironment {
    Initial,
    Disabled { branch: String, domains: DomainSet, exposure: Exposure },
    Enabled  { branch: String, domains: DomainSet, exposure: Exposure },
}

#[serde(tag = "state", rename_all = "snake_case")]
pub enum WpEnvironment {
    Initial,
    Disabled { domains: DomainSet, exposure: Exposure },
    Enabled  { domains: DomainSet, exposure: Exposure },
}

#[serde(tag = "type", rename_all = "snake_case")]
pub enum Exposure {
    InternalOnly        { allowed_groups: Vec<Id>, allowed_users: Vec<Id> },
    CloudflareProtected { allowed_groups: Vec<Id>, allowed_users: Vec<Id> },
    CloudflarePublic,
}

```

### 6.2 Example

```json
{
  "schema_version": 1,
  "projects": {
    "mail-guard": {
      "display_name": "Mail Guard",
      "description": "Alias sender tracker and local AI spam triage",
      "owner": "stefan",
      "kind": "git_app",
      "repo": {
        "mode": "forgejo_primary",
        "repo": "stefan/mail-guard",
        "github_push_mirror": {
          "owner": "stefanveltmaat",
          "repo": "mail-guard",
          "visibility": "public",
          "branches": ["main"]
        }
      },
      "staging": {
        "state": "enabled",
        "branch": "staging",
        "domains": { "canonical": "mail-guard-staging.family.com", "additional": [] },
        "exposure": { "type": "internal_only", "allowed_groups": [], "allowed_users": ["stefan"] }
      },
      "production": {
        "state": "enabled",
        "branch": "main",
        "domains": { "canonical": "mail.stefanveltmaat.com", "additional": [] },
        "exposure": { "type": "cloudflare_protected", "allowed_groups": [], "allowed_users": ["stefan"] }
      },
      "ecosystem_roles": [],
      "internal_bindings": {
        "mail_service": "stefan",
        "llm_access": true,
        "persistent_data": true
      }
    },
    "moms-garden-blog": {
      "display_name": "Garden Blog",
      "description": "Mom's gardening blog",
      "owner": "mom",
      "kind": "wordpress",
      "php_version": "8.3",
      "staging": {
        "state": "enabled",
        "domains": { "canonical": "garden-staging.family.com", "additional": [] },
        "exposure": { "type": "cloudflare_protected", "allowed_groups": ["family"], "allowed_users": [] }
      },
      "production": {
        "state": "enabled",
        "domains": { "canonical": "garden.family.com", "additional": [] },
        "exposure": { "type": "cloudflare_public" }
      },
      "protect_wp_admin": true
    }
  }
}

```

### 6.3 Constraints

* `owner` MUST reference an existing user in `access.json` with `features.projects == true`.
* `internal_bindings.mail_service` (when non-null) MUST reference a user with `features.email_sync == true`.
* All `allowed_groups` and `allowed_users` MUST exist in `access.json`.
* When `kind == "wordpress"` and `protect_wp_admin == true`, `/wp-admin` and `/wp-login.php` on both `staging` and `production` MUST be gated behind Passkey Access (restricted to `owner` + `admins`) even when `exposure` is `cloudflare_public`.