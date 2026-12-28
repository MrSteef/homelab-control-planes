# `homelab-control-planes` Implementation Specification

## 1. Overview & Architecture

`homelab-control-planes` is a single Cargo workspace monorepo compiling **four isolated binaries** that manage the declarative GitOps state in `homelab-state` (defined in `SCHEMAS.md`) and track household presence.

### 1.1 Tech Stack
- **Backend Framework:** Laravel Rust (Axum + Tokio), pinned in `Cargo.lock`.
- **Frontend (Web Apps):** Inertia + React + TypeScript + Tailwind + shadcn UI SDK (`npx shadcn add shadcn/laravel-starter-kits/rust-react`), pinned in `package-lock.json`.
- **Job Progress:** Active-only HTTP polling (for deploy progress and WordPress promotion jobs). Pages ask every 1–2 seconds while a job is in progress and stop as soon as it has completed or failed. There is no WebSocket server, so no extra daemon or proxy rule either.
- **Database (`apps/presence` only):** SQLite in WAL mode (`sqlx` with compile-time checked migrations).
- **Git Backend:** System `git` CLI invoked asynchronously (`tokio::process::Command`).

### 1.2 Workspace Layout
```text
homelab-control-planes/
├── Cargo.toml
├── docs/
│   ├── SCHEMAS.md
│   └── SPEC.md
├── crates/
│   ├── homelab-state-core/   # All 5 schemas, tagged enums, cross-file validator, flock + ETag, Git engine
│   ├── homelab-auth/         # Dual-issuer JWT verifier (Cloudflare Access + Pocket ID) & RBAC extractor
│   ├── homelab-adapters/     # Async adapter traits, live CloudflareAdapter, and dev/mock implementations
│   └── homelab-web/          # Shared by the 3 web apps: Inertia/Axum plumbing, auth middleware, presence, ETag checks, offline-safe Cloudflare sync
├── apps/
│   ├── presence/             # Headless HTTP API + SQLite (presence_latest + presence_events)
│   ├── settings/             # Web app: settings.<zone> (access, system, settings.json, audit, heatmap)
│   ├── app-store/            # Web app: app-store.<zone> (apps.json, curated + full catalog, live deploy)
│   └── projects/             # Web app: projects.<zone> (projects.json, GitApp + WordPress workflows)
└── scripts/
    └── seed-dev-state.sh     # Initializes a realistic local homelab-state Git repo for desktop dev

```

---

## 2. Shared Crates Specification

### 2.1 `crates/homelab-state-core`

1. **Types & Validation:** Implements every struct, tagged enum, and cross-file invariant in `SCHEMAS.md` with unit tests verifying invalid states fail deserialization or validation.
2. **Cross-Process Locking & Concurrency:**
* Acquires OS `flock` on `<STATE_REPO_PATH>/.homelab-state.lock`.
* `read_snapshot()` takes `LOCK_SH`, reads all 5 JSON files, computes per-entity SHA-256 ETags, and releases `LOCK_SH`.
* `mutate(expected_entity_etag: Option<EntityEtag>, mutation_fn, commit_meta)` takes `LOCK_EX`, re-reads all 5 files fresh from disk, verifies `expected_entity_etag` if provided (returning `StateError::Conflict` / HTTP `409` only on same-entity mismatch), runs `mutation_fn`, validates ALL cross-file invariants, writes modified file(s) atomically via temp file + `rename`, runs `git add` + `git commit`, optionally runs `git push` if `GIT_AUTO_PUSH=true`, and releases `LOCK_EX`.


3. **Git Audit Trail:**
* Commit author: `<User Display Name> <<user_email>>`
* Commit committer: `<App Name> <control-plane@<canonical_zone>>`
* Commit body trailers (parsed using `git log --format=...`):
* `Initiated-By: <user_id>`
* `Target-Entity: <kind>:<id>` (repeatable; e.g., `user:mom`, `settings-profile:family`, `project:mail-guard`)
* `Change-Summary: <short human summary>`
* `Origin-Host: <request Host header>`
* `Client-Device: <parsed OS/Browser summary from User-Agent>`
* `Client-IP: <CF-Connecting-IP or X-Real-IP>`
* `App-Version: <crate git/semver version>`


* **Privacy filter:** Querying logs for a non-admin MUST filter strictly to commits containing `Target-Entity: user:<self>` and MUST strip `Client-IP` before serialization to Inertia props.
* **Safe Revert (Admin):** Runs `git revert --no-commit <sha>` inside `LOCK_EX`, loads and validates all 5 resulting JSON files against all cross-file invariants, and either commits with `Reverts: <sha>` + standard trailers or runs `git revert --abort` and returns a structured conflict/invariant error.


4. **Orphan Pruning:** Provides `find_orphans()` and `prune_orphans()` detecting entries in `settings.json` or `apps.json` whose `user_id` no longer exists in `access.json`.

### 2.2 `crates/homelab-auth`

1. **Dual-Issuer Cryptographic JWT Verification (Zero Auth-Bypass Code):**
* Verifies requests against two configured OIDC/JWKS issuers:
1. **WAN (Cloudflare Access):** Reads `Cf-Access-Jwt-Assertion` header; validates RS256 signature against `https://<cloudflare_team_domain>/cdn-cgi/access/certs`, `aud` matching configured `CF_ACCESS_AUD`, `iss`, and `exp`/`nbf`.
2. **LAN / Offline (Pocket ID via `oauth2-proxy`/Caddy):** Reads the access token from `X-Auth-Request-Access-Token` or the ID token from `Authorization: Bearer`. If both are sent and the access token is valid but has no `email` claim, the ID token is used; an invalid access token is never rescued by the other header. Whichever token supplies `email` gets the full check: signature (`RS256` or `ES256`, fixed by the matching key in `<oidc_issuer>/.well-known/jwks.json`), `iss`, `aud` matching configured `OIDC_CLIENT_ID`, and `exp`/`nbf`.


* JWKS keys are cached in memory with background refresh and graceful fallback to cached keys during internet outages.
* Extracts `email` claim (lowercased), resolves active user (`enabled == true`) in `access.json`, and injects `AuthenticatedUser { user_id, email, display_name, role, features, groups }` into request extensions. Unknown or disabled users receive HTTP `403`.


2. **Test Harness (`JwksSource` trait):**
* Production uses `HttpJwksSource`.
* Integration tests inject `InMemoryJwksSource` backed by an ephemeral RSA keypair to mint real signed JWTs for any user, role, expired token, tampered signature, or wrong `aud`—exercising the exact production verifier.
* Debug builds (`#[cfg(debug_assertions)]`, completely omitted from `--release`) may optionally load a local test key via `DEV_TEST_JWKS_PATH` strictly for offline UI development.



### 2.3 `crates/homelab-adapters`

Define async traits selectable via env vars (`ADAPTER_CLOUDFLARE=live|dry_run`, `ADAPTER_DEPLOY=mock|nixos`, `ADAPTER_SECRETS=dev|sops`, `ADAPTER_CATALOG=static|nixpkgs`, `ADAPTER_HEALTH=mock|nixos`, `ADAPTER_PROJECTS=mock|nixos`):

1. **`CloudflareAdapter` (Live implementation built in Milestone 2):**
* **Locally-Managed Tunnel Model:** Does NOT touch Tunnel ingress configuration (owned declaratively by `cloudflared` / NixOS).
* **Idempotent Reconciliation (`sync_from_state(&StateSnapshot)`):**
* **Access Groups & Applications:** Creates/updates/deletes Cloudflare Access Apps and Policies for every Cloudflare-exposed core service (`settings`, `app_store`, `ai`, `nas`, `photos`, `desktop`, `code`, `projects`) and every `Enabled` project with `exposure == CloudflareProtected` (plus `/wp-admin*` and `/wp-login.php` sub-path apps when `WordPress.protect_wp_admin == true`).
* **Inactive Seat Reclamation:** Lists Cloudflare Access seats, compares against enabled users in `access.json` and `inactive_seat_reclaim_days`, and revokes seats for disabled/deleted users (plus dry-run preview endpoint).
* **Tunnel-Owned DNS `CNAME` Records:** For every Cloudflare-exposed hostname, ensures a proxied `CNAME` record pointing to `<cloudflare_tunnel_id>.cfargotunnel.com` exists in the matching zone.
* **Strict Safety Guardrail:** MUST NEVER modify or delete any DNS record that is not a `CNAME` whose current target equals `<cloudflare_tunnel_id>.cfargotunnel.com` (protecting `MX`, `TXT`, `SPF`, `DKIM`, and external records).


* `DryRunCloudflareAdapter` computes and logs the exact diff (`Create` / `Update` / `Delete`) without HTTP calls.


2. **`PackageCatalogAdapter`:** Serves both a curated GUI shelf (icons, categories, descriptions, Nix attr name) and a searchable full desktop catalog.
3. **`DeployAdapter`:** Triggers rebuild/sync (`comin fetch` + device pings in NixOS; 3-second staged mock progress stream in dev) and returns per-device sync state (`synced_commit_sha`, `status`).
4. **`SecretsAdapter`:** Writes user-scoped secrets (`users.<id>.inboxes.<inbox_id>`, `users.<id>.chromebook_password_hash`) and admin system keys. Dev implementation stores masked entries in a gitignored `.dev-secrets.json`.
5. **`FleetHealthAdapter`:** Returns ZFS pool/SMART health, latest vault PGP `.zip` backup age (warning when older than `vault_zip_max_age_days`), `/nix/store` size + GC trigger, and `comin` deployment status.
6. **`ProjectProvisionerAdapter`:** Runs the projects on the server. Long-running methods return a progress stream.
* `provision(id, project)`: Makes the repositories and environments on the server match the saved project. Called after a project was added or changed; safe to repeat.
* `status(id)`: Returns when the repositories were last in sync (`mirror_synced_at`) and, per enabled environment, what is deployed (`commit_sha`, which is empty for WordPress, and `deployed_at`). Empty until something was provisioned.
* `sync_mirror(id, repo)`: Forgejo/GitHub mirror sync.
* `run_wordpress_job(id, job)`: WordPress staging/prod jobs (`copy_prod_to_staging`, `promote_staging_to_prod`, `rollback_prod`).
* `list_snapshots(id)`: The snapshots available for rollback, newest first.

---

## 3. Application Specifications

### 3.1 `apps/presence` (Headless Service)

* **Auth:** Internal shared secret header `X-Presence-Secret` (`PRESENCE_API_SECRET`).
* **SQLite Schema:**
* `presence_latest(user_id TEXT, target_type TEXT CHECK(target_type IN ('device','web_app')), target_id TEXT, last_seen_at INTEGER NOT NULL, device_commit_sha TEXT, PRIMARY KEY(user_id, target_type, target_id))`
* `presence_events(id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL, target_type TEXT NOT NULL, target_id TEXT NOT NULL, seen_at INTEGER NOT NULL)` + index on `(seen_at)` and `(user_id, target_type, target_id, seen_at)`.


* **Endpoints:**
* `POST /api/heartbeat`: Accepts `{ user_id, target_type, target_id, device_commit_sha? }`. Applies a **60-second in-memory debounce** per `(user_id, target_type, target_id)` before writing to `presence_latest` (upsert) and appending to `presence_events`.
* `GET /api/matrix`: Returns `(user × device)` and `(user × web_app)` grids with server-computed row `max()`, column `max()`, and recency buckets (`online`: under 5 min, `today`: under 24h, `recent`: under 7d, `older`, `never`).
* `GET /api/user/{user_id}/devices`: Returns only that user's personal device sync states (`last_seen_at`, `device_commit_sha`) for the compact App Store / Settings dropdown.
* **Retention Worker:** Periodic task reading `system.json -> maintenance.presence_history_retention_days`. If `null`, keeps `presence_events` indefinitely; otherwise deletes rows older than `N` days.



### 3.2 `apps/settings` (`settings.<zone>`)

| Route / Section | Standard User | Admin | Key Behavior |
| --- | --- | --- | --- |
| **My Settings (`/`)** | Own `settings.json` overrides & reset-to-base | Same + pick any user | Displays effective value, inherited profile base, and compact per-device sync dropdown in header. |
| **My Account (`/account`)** | View own enabled features; self-service add/toggle/delete own `inboxes[]` (if `email_sync`); set own Chromebook password (if `chromebook`) | Same for self or any user | Never displays existing secrets; write-only password/token forms route to `SecretsAdapter`. |
| **Activity Log (`/activity`)** | Commits targeting `user:<self>`, `Client-IP` stripped | All commits, full filters, raw `Client-IP`, 1-click validated `Revert` | Paginated Git log parser showing human summary, diff viewer, and trailers. |
| **Users & Groups (`/admin/users`, `/admin/groups`)** | `403` | Full CRUD, feature checkboxes, group memberships, `shared_nas_access`, `ecosystem_roles`, soft disable, prune orphans | Saves trigger background `CloudflareAdapter::sync_from_state` with live sync status toast + manual "Sync Cloudflare Now" / "Preview Diff" button. |
| **Settings Profiles & Drift (`/admin/profiles`)** | `403` | Create/edit/delete profiles, **3-mode cascade modal** on default edits, **per-profile Deviation Matrix tables** | Separate table per profile highlighting In Sync, Outdated Default, and User Override with 1-click Sync to Profile. |
| **Fleet & Heatmap (`/admin/fleet`)** | `403` | Calls `apps/presence` `GET /api/matrix` | Renders `(user × device)` and `(user × web_app)` recency heatmaps with row/column `max()` rollups + `comin` commit alignment. |
| **System, Health & Secrets (`/admin/system`)** | `403` | Edit `system.json`, view ZFS/SMART/vault `.zip` age alerts, trigger Nix GC, rotate system API tokens | Enforces single `server` device and global domain uniqueness. |

### 3.3 `apps/app-store` (`app-store.<zone>`)

* **Access Gate:** Requires `user.features.web_desktop || user.features.chromebook || user.role == Admin` (otherwise friendly "Desktop access not enabled" screen).
* **Catalog View (`/`):**
* Clean **Curated Shelf** by default (categorized cards with icons, descriptions, Installed / Included in Profile / Removed badges, 1-click Install / Remove / Reset to Default).
* Secondary toggle/tab: **Search Full Catalog** (queries `PackageCatalogAdapter` desktop-filtered catalog; admins may also add arbitrary valid Nix attribute names).
* Header contains a **compact, unobtrusive Device Sync Status dropdown** (calling `apps/presence` `GET /api/user/{self}/devices` + `DeployAdapter`) and live install progress via active-only HTTP polling.


* **Admin App Profiles & Drift (`/admin/profiles`):** Identical named-profile manager, 3-mode cascade modal, and per-profile Deviation Matrix tables for `apps.json`.

### 3.4 `apps/projects` (`projects.<zone>`)

* **Access Gate:** Requires `user.features.projects || user.role == Admin` (`403` otherwise).
* **Dashboard (`/`):**
* Standard users see **only** projects where `owner == self`.
* Admins see a clean top toggle: **My Projects** vs. **Other Users' Projects** (plus an "All" option if filtered).


* **Project Creation (`/admin/new` — Admin Only):** Create `git_app` or `wordpress` project, assign `owner`, configure domains, exposure (`internal_only`, `cloudflare_protected`, `cloudflare_public`), `protect_wp_admin` (default `true`), mirrors, and `internal_bindings`. Triggers Cloudflare sync on save.
* **Project Detail (`/projects/{id}`):**
* **`git_app` (Owner or Admin):** Edit repo/mirror settings, toggle staging/prod (`Initial` / `Disabled` / `Enabled`), edit `allowed_groups`/`allowed_users` (non-admin owners cannot alter domains or `internal_bindings`), view live mirror/deploy status.
* **`wordpress` (Owner or Admin):** Simple, Mom-friendly interface showing live Staging & Production links, who can preview Staging (`allowed_groups`/`allowed_users`), and three safe actions with confirmation modals + live progress via active-only HTTP polling:
1. **Copy Production to Staging**
2. **Promote Staging to Production** (auto-snapshots prod first)
3. **Rollback Production** (pick from recent pre-promote snapshots)





---

## 4. Configuration Contract (Environment Variables)

Every binary reads configuration strictly from environment variables so desktop dev and NixOS containers use the exact same binary. A binary that misses a required variable, or gets an invalid value, names it and refuses to start. An empty value counts as missing.

| Variable | Used by | Required | Meaning |
| --- | --- | --- | --- |
| `STATE_REPO_PATH` | all | yes | Path to the `homelab-state` Git clone. |
| `GIT_AUTO_PUSH` | all | no (`false`) | `false` (desktop dev) or `true` (NixOS): push after every commit. `presence` never commits. |
| `APP_HOST`, `APP_PORT` | all | yes | Bind address (e.g., `127.0.0.1` and `3000`). |
| `PRESENCE_API_SECRET` | all | yes | Shared secret between `presence` and the web apps. |
| `RUST_LOG` | all | no (`info`) | Log filter. Logs go to stdout or stderr. |
| `PRESENCE_DATABASE_PATH` | `presence` | yes | SQLite file, created if it does not exist. |
| `PRESENCE_API_URL` | web apps | yes | Internal URL of `presence`. |
| `APP_BASE_PATH` | web apps | no (`.`) | Directory with the app's `resources/views` and built `public`. May be read-only. |
| `APP_KEY` | web apps | yes | Encrypts the session cookie: `base64:` and 32 random bytes. Keep it the same across restarts. |
| `APP_URL` | web apps | no (`http://localhost`) | Public address. The app's domains in `system.json` are accepted as well. |
| `APP_ENV` | web apps | no (`production`) | `production` (NixOS) or `local`. |
| `APP_DEBUG` | web apps | no (`false`) | Shows the details of server errors in the browser. Never `true` on NixOS. |
| `CF_ACCESS_AUD` | web apps | yes | Cloudflare Access Application Audience tag for this app. |
| `OIDC_CLIENT_ID` | web apps | yes | Pocket ID client ID for this app; the required `aud` of every Pocket ID token. |
| `ADAPTER_CLOUDFLARE` | `settings`, `projects` | yes | `live` or `dry_run`. |
| `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID` | `settings`, `projects` | with `live` | API access for the live adapter. |
| `CF_ACCESS_ALLOWED_IDPS` | `settings`, `projects` | no | Comma-separated identity provider IDs that Access applications offer. Must be the same in both apps. Without it, what is set at Cloudflare stays. |
| `ADAPTER_HEALTH` | `settings` | yes | `mock` or `nixos`. |
| `ADAPTER_SECRETS` | `settings` | yes | `dev` or `sops`. |
| `ADAPTER_CATALOG` | `app-store` | yes | `static` or `nixpkgs`. |
| `ADAPTER_DEPLOY` | `app-store` | yes | `mock` or `nixos`. |
| `ADAPTER_PROJECTS` | `projects` | yes | `mock` or `nixos`. |
| `DEV_TEST_JWKS_PATH` | web apps, debug builds only | no | See Section 2.2. Release builds do not contain it. |

There are no default adapters. `nixos`, `sops` and `nixpkgs` are reserved: a binary refuses to start with them until they are implemented together with `homelab-core`.

---

## 5. Phased Implementation Milestones

Each milestone MUST compile cleanly (`cargo check --workspace`), pass unit + integration tests (`cargo test --workspace`), and satisfy `npm run build` for affected frontends before moving to the next.

1. **Milestone 1 — Workspace & Core Crates:**
* Initialize Cargo workspace + `crates/homelab-state-core`, `crates/homelab-auth`, `crates/homelab-adapters`, and `scripts/seed-dev-state.sh`.
* Comprehensive unit tests for all 5 schemas, tagged enums, cross-file validation, 3-mode cascades, `flock` concurrency, per-entity ETags, Git trailers/IP stripping/safe revert, and dual-issuer JWT verification using the ephemeral RSA harness.


2. **Milestone 2 — `apps/presence` + `apps/settings` + Live `CloudflareAdapter`:**
* Build `apps/presence` with SQLite migrations, 60s debounce, matrix computation, retention task, and HTTP API tests.
* Build `apps/settings` with Laravel Rust + Inertia + React + shadcn UI SDK covering all screens in Section 3.2.
* Implement live `CloudflareAdapter` (Access Apps/Policies/Groups, seat reclamation, strictly tunnel-owned CNAMEs, and dry-run diff preview) with HTTP mock tests (`wiremock`).
* **Verification Gate:** Run `apps/settings` + `apps/presence` on desktop behind a locally managed `cloudflared` tunnel and verify real Passkey login, live Git commits, and live Cloudflare Access/CNAME sync.


3. **Milestone 3 — `apps/app-store`:**
* Build `apps/app-store` with curated shelf, full catalog search toggle, compact device-sync dropdown, deploy progress via active-only HTTP polling, and admin named App Profiles + 3-mode cascade + Deviation Matrices.


4. **Milestone 4 — `apps/projects`:**
* Build `apps/projects` with owner scoping, admin "My Projects" / "Other Users' Projects" toggle, admin project creation (`git_app` + `wordpress`), Cloudflare sync triggers, and WordPress Staging/Prod action workflows with active-only HTTP polling for job progress.


5. **Milestone 5 — End-to-End Hardening & NixOS Readiness:**
* Cross-binary integration tests (verifying concurrent writes across `settings`, `app-store`, and `projects` never cause false `409`s or corrupt `.git/index.lock`), orphan pruning tests, and clean `README.md` documenting desktop run commands and NixOS handoff env vars.
