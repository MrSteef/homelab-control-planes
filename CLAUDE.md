# homelab-control-planes

## Source of Truth
- `docs/SCHEMAS.md` defines the production JSON state contract shared with NixOS (`homelab-core`). Adhere to it strictly—do not invent alternative field names or relax validation invariants.
- `docs/SPEC.md` defines the workspace architecture, shared crates, adapter boundaries, and 5-milestone build plan.

## Working Rules
- Implement strictly one milestone at a time from `docs/SPEC.md` Section 5.
- Before reporting a milestone complete, verify `cargo check --workspace`, `cargo test --workspace`, and `npm run build` for any modified web app.
- Keep all external integrations behind traits in `crates/homelab-adapters`.
- Never add auth-bypass flags in production code paths; use the `InMemoryJwksSource` ephemeral RSA test harness from `crates/homelab-auth`.