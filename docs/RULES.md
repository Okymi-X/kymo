# Rules

Project rules from the default workflow apply: secure code, single responsibility, no duplication, design fidelity, no emoji, no AI patterns, no em or en dashes, no AI attribution in git, no commits unless asked.

## Engineering

### Rust
- No `unwrap` or `expect` outside tests and startup. Library errors use `thiserror`.
- Engine crate has no IO, no clock, no randomness except through a passed seed. Other pure crates (`kymo-jeopardy`, `kymo-duel`, `kymo-monitor`, `kymo-instances`) follow the same rule.
- Migrations are numbered in `crates/kymo-server/migrations` and never edited once merged; a change is a new migration.

### Web
- TypeScript strict. No `any`.
- Components small and single purpose. Server state in TanStack Query, local UI state in React.

## Security
- SQL is parameterized only. Handlers validate input with typed structs. A statement built with `format!` may only splice in constants from the code (a table or column name from a fixed list, a fixed WHERE fragment), never a value, and is passed through `sqlx::AssertSqlSafe` to say it was reviewed; sqlx 0.9 refuses a dynamic string without it.
- Passwords hashed with argon2. Secrets from environment only, never in the repository or the docs (use placeholders).
- Every route checks permissions through the extractors (`Player`, `Require<needs::X>`), never by hand in a handler.
- Text that ends up in a config file, a firewall script or a log (hosts, domains, device ids, tokens) is validated against a strict character set first.
- Private keys are written owner-only (`tls::write_private`).

## Testing
- `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test` must pass.
- Engine: unit tests for every format, odd team counts, edit propagation.
- Server: integration tests against in memory SQLite.
- Web: `tsc`, vitest and oxlint; browser flows in Playwright.

## Style
- Tokens from `docs/DESIGN.md` only. Keyboard and screen reader support required.
- Respect `prefers-reduced-motion`.
- User facing text is plain sentences, no emoji, no em or en dashes.

## Operations
- One task per branch (`<type>/T-xxx-slug`), merged into main with `--no-ff`; `docs/TASKS.md` and `docs/MEMORY.md` are updated with each change and `teamflow.py check` passes before a task is done.
- Builds on the development machine are heavy: batch edits and verify once with `-j 2` and the affected tests, not the whole workspace after every change.
- Nothing is pushed unless asked.
