# homelab-control-planes

Four small services that let a household manage its own NixOS homelab from the browser. They never touch a machine directly: every change becomes a validated Git commit in a private repository, and NixOS deploys that.

- [docs/SPEC.md](docs/SPEC.md): what each app does, and how it is built.
- [docs/SCHEMAS.md](docs/SCHEMAS.md): the JSON files, which are the contract with NixOS.

## Architecture

```text
 browser ── Cloudflare Access or Pocket ID ──► settings, app-store, projects ──► presence
                                                     │ validated commits          (SQLite)
                                                     ▼
                                             homelab-state (private Git repository)
                                                     │ comin
                                                     ▼
                                             homelab-core (NixOS) ──► server and devices
```

| Binary | What it is for | Writes |
| --- | --- | --- |
| `settings` | Own settings and account; for admins users, groups, devices, domains, activity log | `system.json`, `access.json`, `settings.json` |
| `app-store` | Apps on desktops and Chromebooks | `apps.json` |
| `projects` | Git apps and WordPress sites | `projects.json` |
| `presence` | Headless: who was last seen on which device and web app | its own SQLite database |

The one exception to that ownership: removing the leftovers of a deleted user, in `settings`, also cleans `apps.json`.

| Crate | What it holds |
| --- | --- |
| `homelab-state-core` | The five schemas, validation across files, the lock and version checks, and the Git audit trail |
| `homelab-auth` | Verifies the signed tokens of Cloudflare Access and Pocket ID |
| `homelab-adapters` | A trait for each external system, with the live and stand-in implementations |
| `homelab-web` | What the three web apps share: sign-in, forms, errors, Cloudflare sync, job progress |

All binaries use one clone of `homelab-state` and take turns with a file lock. A form is only refused as outdated (`409`) if that same user, project or setting changed in the meantime.

Runtime actions, such as promoting a WordPress site, are no state changes. They appear in the server log and not in Git, so that they never trigger a deployment.

## Desktop quickstart

You need Linux or WSL2, with [rustup](https://rustup.rs), Node.js 22 or newer, Git, OpenSSL and a C compiler. On Windows, clone the repository inside WSL. The right Rust version installs itself.

```sh
scripts/dev.sh
```

This creates `./dev-state`, builds the frontends if they were never built, and runs all four apps until you press Ctrl+C:

| App | Address |
| --- | --- |
| `settings` | http://localhost:3000 |
| `presence` | http://127.0.0.1:3001 |
| `app-store` | http://localhost:3002 |
| `projects` | http://localhost:3003 |

Until you set up sign-in, every page answers `401`. There is deliberately no way around that; see [below](#sign-in-through-a-cloudflare-tunnel).

### Step by step

`scripts/dev.sh` does the following, which you can also do by hand:

```sh
scripts/seed-dev-state.sh            # creates ./dev-state from fixtures/valid

cp .env.example .env                 # presence and settings
cp apps/app-store/.env.example apps/app-store/.env
cp apps/projects/.env.example apps/projects/.env
# Fill in the empty values. An APP_KEY: echo "base64:$(openssl rand -base64 32)"

for app in settings app-store projects; do
  (cd "apps/$app" && npm ci && npm run build)
done

# Each in its own terminal, from the root of the repository:
(set -a; . ./.env; APP_PORT=3001; cargo run -p presence)
(set -a; . ./.env; cargo run -p settings)
(set -a; . ./apps/app-store/.env; cargo run -p app-store)
(set -a; . ./apps/projects/.env; cargo run -p projects)
```

`scripts/seed-dev-state.sh` refuses to touch an existing directory. With `--force` it starts over, but only if it made that directory itself.

### Sign-in through a Cloudflare tunnel

You need a domain at Cloudflare and a Zero Trust team.

1. Create the tunnel, and note its ID:

   ```sh
   cloudflared tunnel login
   cloudflared tunnel create homelab-dev
   ```

2. Put your own values in `dev-state/data/system.json` (`domains`, `auth.cloudflare_team_domain`, `auth.cloudflare_tunnel_id`), and your email address in `dev-state/data/access.json`. Every domain in `projects.json` must be in one of your zones too. Then commit, because the apps refuse to work on uncommitted changes:

   ```sh
   git -C dev-state commit -am "Use my own domains"
   ```

3. Write `cloudflared-dev.yml` in the root of this repository. Git ignores it.

   ```yaml
   tunnel: <tunnel ID>
   credentials-file: /home/you/.cloudflared/<tunnel ID>.json
   ingress:
     - hostname: settings.example.com
       service: http://localhost:3000
     - hostname: app-store.example.com
       service: http://localhost:3002
     - hostname: projects.example.com
       service: http://localhost:3003
     - service: http_status:404
   ```

   `presence` is internal and does not belong here.

4. Point the hostnames at the tunnel and start it:

   ```sh
   cloudflared tunnel route dns homelab-dev settings.example.com   # and the other two
   cloudflared tunnel --config cloudflared-dev.yml run homelab-dev
   ```

5. In Zero Trust, create a self-hosted Access application for each hostname. Name them exactly `homelab: settings`, `homelab: app_store` and `homelab: projects`, so that the live adapter recognizes them. Copy each audience tag into `CF_ACCESS_AUD` of that app, and restart.

`ADAPTER_CLOUDFLARE=dry_run` only shows what would change. With `live`, saving in `settings` or `projects` changes your real Access applications, groups, seats and DNS records. It never touches a DNS record that does not point at this tunnel. Look at "Preview changes" first.

## Configuration

Everything comes from environment variables, and the same binary runs on the desktop and on NixOS. A missing or invalid required variable stops the start with its name; an empty one counts as missing. [docs/SPEC.md](docs/SPEC.md#4-configuration-contract-environment-variables) has the contract, and the `.env.example` files have working values for the desktop.

The web apps also read a `.env` file in the directory they start from. Variables that are already set win.

### All four

| Variable | Required | Desktop | NixOS |
| --- | --- | --- | --- |
| `STATE_REPO_PATH` | yes | `./dev-state` | The clone of `homelab-state` |
| `GIT_AUTO_PUSH` | no, `false` | `false` | `true` |
| `APP_HOST`, `APP_PORT` | yes | `127.0.0.1`, 3000 to 3003 | An address that only the proxy can reach |
| `PRESENCE_API_SECRET` | yes | Any value | A secret, the same for all four |
| `RUST_LOG` | no, `info` | | |

### `presence`

| Variable | Required | Meaning |
| --- | --- | --- |
| `PRESENCE_DATABASE_PATH` | yes | SQLite file. Created if it does not exist. |

### `settings`, `app-store` and `projects`

| Variable | Required | Meaning |
| --- | --- | --- |
| `PRESENCE_API_URL` | yes | Where `presence` runs |
| `APP_BASE_PATH` | no, `.` | Directory with `resources/views` and the built `public`. May be read-only. |
| `APP_KEY` | yes | Encrypts the session cookie. A secret that stays the same across restarts. |
| `APP_URL` | no, `http://localhost` | Public address of the app |
| `APP_ENV` | no, `production` | `local` on the desktop |
| `APP_DEBUG` | no, `false` | Shows error details in the browser. Never on NixOS. |
| `CF_ACCESS_AUD` | yes | Audience tag of the app's own Access application |
| `OIDC_CLIENT_ID` | yes | The app's own client ID at Pocket ID |
| `DEV_TEST_JWKS_PATH` | no | Debug builds only: public keys for tokens you sign yourself. Release builds do not contain it. |

### Only with Cloudflare: `settings` and `projects`

| Variable | Required | Meaning |
| --- | --- | --- |
| `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID` | with `live` | `.env.example` lists the permissions of the token |
| `CF_ACCESS_ALLOWED_IDPS` | no | Identity providers that Access offers, separated by commas. With a different value in each app, they undo each other's changes. |

### Adapters

There are no defaults, so a server can never fall back to a stand-in unnoticed. The values for NixOS are reserved, and a binary refuses to start with them until they exist.

| Variable | Used by | Works today | Follows with `homelab-core` |
| --- | --- | --- | --- |
| `ADAPTER_CLOUDFLARE` | `settings`, `projects` | `live` (`LiveCloudflareAdapter`), `dry_run` | Nothing: `live` is the one for production |
| `ADAPTER_SECRETS` | `settings` | `dev`: records only that a secret was set, and throws the value away | `sops` |
| `ADAPTER_HEALTH` | `settings` | `mock`: made-up health of disks, backups and the Nix store | `nixos` |
| `ADAPTER_CATALOG` | `app-store` | `static`: a fixed sample of apps | `nixpkgs` |
| `ADAPTER_DEPLOY` | `app-store` | `mock`: pretends for three seconds | `nixos` |
| `ADAPTER_PROJECTS` | `projects` | `mock`: pretends for three seconds, forgets everything on a restart | `nixos` |

## Handoff to NixOS

What `homelab-core` can rely on, and what it has to provide:

- **State.** `homelab-core` reads `data/*.json` as described in [docs/SCHEMAS.md](docs/SCHEMAS.md). `fixtures/valid/data` has a complete, valid example with every variant, for its evaluation tests.
- **One clone.** All four services use the same clone, need to write to it (`presence` only to `.homelab-state.lock`), and need `git` in their `PATH`. Run them as one user, or Git refuses a repository that belongs to somebody else.
- **One writer.** With `GIT_AUTO_PUSH=true`, the clone needs an upstream branch and credentials that work without a prompt. The services push and never pull. If something else pushes to that branch, their pushes fail until you bring the clone up to date; the commits stay safe in the clone.
- **Frontends.** Ship `resources/views` and `public` of each web app next to its binary, and point `APP_BASE_PATH` there.
- **Secrets.** `APP_KEY`, `PRESENCE_API_SECRET` and `CLOUDFLARE_API_TOKEN` belong in an `EnvironmentFile` from `sops-nix`, not in the Nix store.
- **Proxy.** Requests must come through `cloudflared` or through Caddy with `oauth2-proxy`, on the same machine. They have to keep the `Host` header, and Caddy has to set `X-Real-IP` itself.
- **Restarts.** The issuers of tokens are read at the start. Restart the web apps after changing the identity domain or the Cloudflare team.
- **Adapters.** Implement the traits in `crates/homelab-adapters` behind the reserved values above. The apps need no changes for that beyond choosing them.

## Testing

```sh
cargo check --workspace
cargo clippy --workspace --all-targets
cargo test --workspace

for app in settings app-store projects; do
  (cd "apps/$app" && npm ci && npm run build)
done
```

The Rust tests need neither the frontends nor a network, apart from downloading dependencies.

`tests/e2e` starts the four real binaries on one fresh state repository, and signs in with real tokens from a throwaway key. It builds them first, so the first run takes a while.

```sh
cargo test -p homelab-e2e                      # only the end-to-end tests
cargo test -p homelab-e2e -- --ignored         # release binaries refuse development keys; takes minutes
```
