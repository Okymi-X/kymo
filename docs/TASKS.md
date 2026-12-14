# Tasks

## T-001 Done
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] P1 server foundation: migration 0015 (event, user, player_team, player_team_member, event_participant, team_invite, token.user_id; tournaments backfilled into events and linked by event_id; old activity table renamed from `event` to `activity`), injectable clock in AppState, player accounts (register, player-login, /me, ban, registration switch), extractors `Player` and `Require<needs::X>` on kymo_core::Role::can, events API (public list/show with effective_state, admin CRUD, state machine, participants), solo and team registration, teams (create, join by code, leave, kick, rotate code, member-only reads), admin users. 11 new integration tests in tests/players.rs, existing 40 untouched. Open: team_invite table unused, tournament state is not synced to its event after creation, web UI (P6)
- [x] Bracket as a map: bounded viewport, drag to pan with momentum, Ctrl+wheel and pinch zoom at the cursor, wheel pans (and releases to the page at the edges), arrows and +/-/0/F, minimap with click to jump, Show everything, Reset, Locate my team; drags never open a match. Pure math tested (9), e2e for drag, zoom, keys, reset, fit and no accidental clicks
- [x] Back navigation: back link on every sub page, header back button on phones; nav bar with live badge, wide search, light/dark switch (remembered), scroll shadow
- [x] Match scheduling (time and place), activity entries, calendar feed (.ics), follow chip countdown (engine 2, API 1, schedule tests 9, e2e 1)
- [x] Embeddable view (/embed/{slug}, iframe snippet dialog, transparent for stream overlays, only embed pages can be framed), print styles, 100 team demo tournament (CTF World Open)
- [x] Stage mode (/t/{slug}/stage): projector screen with a rotating bracket, standings or groups (15 s, pause, arrows, F for full screen), Up next, live Latest, champion takeover; Stage mode link on every started tournament. 1 e2e (17 total)
- [x] Navigation rework: primary link with active state, organizer menu (Appearance, API tokens, sign out, keyboard friendly), tournament title and progress move into the header when the page title scrolls away. Activity tab (public timeline with corrections), follow a team (remembered in the browser, chip with next match, highlighted in the bracket). 3 e2e
- [x] Demo data: `kymo-server seed-demo`, POST /admin/demo and a Load sample tournaments button; eight tournaments plus three Jeopardy events with challenges, hints, players and solves, safe to run again
- [x] No flash on refresh: server inlines the saved look (CSS, data-scheme, title, JSON) into index.html, the app seeds its cache from it. Appearance page rebuilt: presets, brand and tagline, color mode, density, live preview with real components, sticky save bar. Server 2 tests, web 8 tests, e2e 1
- [x] Activity log API (events table, GET /tournaments/{slug}/activity, corrections marked), 1 test
- [x] Groups then knockout: snake seeded groups (2 to 8, 3 to 32 teams), top 1 to 4 advance, knockout fills when the groups finish and follows group edits until a knockout match is played, same group rematches avoided in round one. Engine 6 tests, API 1, stats 3, e2e 1. Groups view with a table per group and folded fixtures
- [x] Round robin: circle method schedule (3 to 32 teams), draws allowed, 3/1/0 points, table by points then goal difference then goals, champion when all matches are played; Standings with D and Pts, Schedule board by round, e2e (engine 7 tests, API 1, stats 4)
- [x] QA round 1 (two independent review passes, 17 distinct findings, 2 not reproduced) fixed: per client login throttle with Retry-After, JSON error envelope for all API errors, hidden character and score validation, unicode slugs, SSE and static 404s, server side logout, roster editor state and start errors, standings ranking with third place, long name overflow, live site name preview. 4 new API tests, 3 new e2e, 1 new ranking test
- [x] Data views: standings, matches, teams, team dialog with path, hover highlight, CSV export, wide bracket area (12 stats tests, 1 e2e)
- [x] Design polish: responsive sticky header, PageTitle, depth tokens, dialog motion, fit to width bracket, larger touch targets, empty state
- [x] Home redesign: display type, status filter with counts, cards with avatar stack and match progress, skeletons, empty state. Engine progress() (2 tests), API progress field (1 test)
- [x] Appearance settings in the DB (GET /settings, admin PUT and reset, migration 0005, 1 API test), Appearance page with live preview and AA contrast check, 4 theme tests, e2e
- [x] Optional third place match for single elimination: engine (5 tests), tournament option (migration 0004, 1 API test), layout under the final (2 tests), create form checkbox, e2e
- [x] Team avatars via blobatar (deterministic from team name) on match cards, roster rows and the champion banner
- [x] Forfeit wins: engine (4 tests), PUT .../forfeit endpoint (1 test), dialog buttons, W/FF on the card, e2e test
- [x] Web: command palette (Ctrl/Cmd K, filter, arrows, enter), 4 unit tests and 1 e2e test
- [x] Repo published at github.com/Okymi-X/kymo, MIT license added
- [x] Playwright e2e (system Chrome): organizer plays a 4 team knockout to a champion, public view is read only, bad password rejected
- [x] API test plays a 7 team double elimination tournament to a champion over HTTP (7 API tests total)
- [x] Web: single canvas layout with links from winners and losers into the grand final (9 layout tests), verified in browser
- [x] Web: API token panel (create with one time secret, list, revoke via dialog), checked in browser
- [x] Server: sessions and API tokens stored hashed (sha256) in SQLite, survive restarts; /admin/tokens list, create, revoke; test added
- [x] Seeding by qualifier score (team score column, roster editor, API), confirm dialog replaces window.confirm
- [x] Server: login throttle (5 failures per minute shared budget, 429), test added
- [x] Web: bracket layout with SVG connectors and zoom (buttons, ctrl+wheel), layout unit tests (4)
- [x] Web embedded in the server binary (rust-embed), security headers, Dockerfile and compose (image builds and serves UI and API)
- [x] Web: tokens, shell, home, login, live bracket view (SSE), score dialog, drag and drop roster, start/reset/delete. Builds clean, bracket rendering checked in a browser screenshot
- [x] Server: SQLite, tournament/team/match endpoints, admin session auth, SSE (3 integration tests)
- [x] Docs initialized
- [x] Workspace scaffold, engine crate: single and double elimination, byes, edit, undo (11 tests, clippy clean)

## T-002 Done (latest)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Event countdowns show days/hours/minutes/seconds, stay compact, turn yellow under five minutes and red under two; after ending they show elapsed time at coarse human intervals
- [x] Ended event elapsed labels abbreviate hours, minutes, days and months while spelling out years
- [x] Right-align the countdown on event cards and event detail pages
- [x] Use a smaller, lighter countdown on event cards while retaining the larger event page version
- [x] Docker development override layers on production Compose; it keeps the same bind address, database path and volume, while cargo-watch rebuilds the embedded UI and restarts the server
- [x] Auth sessions are shared across tabs for organizer, player, monitor and referee sign-ins; cross-tab storage changes update the UI, and legacy per-tab sessions migrate on load
- [x] P8 experience pass: instances wait for the service to answer, show no address before that or after the container dies, fail with a reason, rotate addresses and are listed per event; one dialog framework with sticky header and footer, scroll lock, a discard guard and a redesigned challenge editor with live validation; the sign-up form explains closed sign-ups up front and validates as you type; plain language errors everywhere and no more generic token message; controls that respond at once; a race that signed a freshly signed in referee out is fixed. Evidence: Rust 310 tests, web unit 97, browser 42, clippy and tsc clean, and screenshots of the editor and the instance states taken against real containers
- [x] P7 private VPN per player, built and tested except one real container run: kymo-vpn crate (addressing 7 tests, PKI 7, profile 4, firewall rules 4, gateway fake 2, OpenSSL interop 1), lab networks and placement in kymo-instances (16 tests), migration 0019, server service and routes (tests/vpn.rs 15), event network mode, bundles carry it, health and ops page, web panels (player profile download, instance note, admin network mode, ops gateway section), e2e 40, README deployment and VPN guide, deploy/ examples (systemd, Caddy, nginx, env, gateway image)
- [x] P3 Docker runtime verified against a live daemon (rootless Podman through its Docker compatible socket): start, publish a port, serve, find by label, stop, no leftover container or network. Stop kills immediately (21 s to 0.9 s). tests/docker.rs in kymo-instances, skipped unless KYMO_TEST_IMAGE is set. Lab images in lab/. Full player flow with real containers checked on a throwaway server
- [x] P6 web UI: player accounts (sign in, create account, profile), events list and event page (register, challenge board, challenge dialog with hints, downloads, instance panel and flag form, scoreboard, my progress), team page, admin events (create, import, overview, challenges editor, participants, submissions, instances), users, operations, monitor (traffic, rate limits, bans, audit). Server: `registered` flag on GET /events/{slug}, request log keeps the original path. Evidence: web unit tests 87, e2e 39 (2 new: player solves a challenge to the scoreboard and the monitor, team create and join), server tests green, clippy clean, tsc clean
- [x] P5 operations: public GET /health, admin GET /admin/ops/health (database, traffic, instances and runtime, job status, per event activity, recent 5xx), consistent snapshot download (VACUUM INTO, organizer only, audited), scheduled backups with retention (KYMO_BACKUP_DIR, _EVERY_HOURS, _KEEP, private 0700/0600), offline `kymo-server restore <file> [--force]` with integrity, schema and Kymo checks that keeps the old file, per event bundle export/import (JSON with flags, hints, attachments, settings; validated whole, drafts by default, ?keep_times ?keep_state), cleanup (expired sessions, old log rows, instance reaper). tests/ops.rs 13, workspace green, clippy -D warnings clean, restore smoke tested on an old-schema database
- [x] P4 monitoring: kymo-monitor crate (rule matching, sliding window limiter with strike escalation, ban expiry; 12 tests), migration 0018, middleware on /api/v1 (ban check, per endpoint rules, request log), /admin/monitor/{requests,summary,rules,bans,audit,events/{id}/submissions}, audit entries for bans, rules, user changes, event state, instance force stop and auto bans, trusted proxy option, log pruning after 7 days. tests/monitor.rs 11 tests, workspace green, clippy -D warnings clean
- [x] P3 instances: kymo-instances crate (spec validation and caps, lifecycle policy, runtime trait, in memory fake, Docker runtime behind the `docker` feature), migration 0017, player start/restart/stop/show, admin list/force stop/reap, reaper task every 30 s (expired, ended event, retired challenge, orphan containers). Evidence: kymo-instances 15 tests, tests/instances.rs 11, workspace green, clippy -D warnings clean. Docker runtime compiled and clippy clean but NOT run against a daemon
- [x] P2 server Jeopardy (migration 0016): categories, challenges, hints, attachments, release/retire, admin test-flag without recording, submission history with filters, submit flow (time gate, duplicate 409, rate limit 429, attempt cap, bad format not counted), hint unlock cost, dynamic points recomputed from solve counts, scoreboard hidden until published, own and team progress with teammate breakdown. Evidence: jeopardy.rs 15 tests; workspace 40+45+41+4+40+15+11 tests, clippy -D warnings clean
- [x] Paginated Matches, Standings, Teams and Activity lists with search
- [x] Stage mode as rotating slides: current round cards, standings pages, bracket overview only when it fits at 0.55 zoom (32 team brackets)
- [x] Rename tournament, JSON backup, 404 page, shortcuts help (?), page tint and avatar toggle in Appearance

- [x] Logo upload (PNG, JPEG, WebP data URI under 60 KB, validated server side) and a tidier match result dialog

- [x] API tokens expire (7 days to 1 year or never) and API tokens cannot mint tokens

- [x] Public list trims rosters (team_count), drag announcements use team names, curved or square bracket lines, map fits under the header

- [x] Organizer tiebreak order (engine, PUT /admin/tournaments/{id}/tiebreak, Decide ties dialog) that also decides group qualifiers; grouped command palette

- [x] Swiss format (engine swiss.rs, rounds column, demo Swiss Open), palette search icon and key chips, select chevron fix

- [x] Per tournament accent color (Color button, scoped CSS), tournament import with schema, README quickstart

- [x] Duplicate tournament, import setup file, undo newest result, page titles, skip link

- [x] Codex QA round 2 fixes: strict import fields, activity search; stage screen fits one screen. Double elimination keeps a 3 team minimum on purpose (two teams is a single final)

- [x] Webhooks (Discord, Slack or any JSON URL) for results, corrections, forfeits, schedules and start/reset; host only is shown, secret path stays hidden

- [x] Referee tokens (scoped, results and schedules only, own sign in), planned time shown above the card, team path lines on round robin and Swiss maps

- [x] Best of 1, 3, 5 or 7 matches entered game by game (engine set_games, PUT .../games, score dialog, demo Grand Finals Bo5)

- [x] Late match panel with one click forfeits, chat link previews, captain result reporting with organizer approval (private link per team)

- [x] Ladder across tournaments, installable manifest, README feature list

- [x] Tournament description (rules, venue) shown under the title, in link previews and kept on duplicate and import

- [x] Bracket image download (PNG, SVG), Playing now marker with LIVE badge, activity line and chat message

- [x] UX audit fixes: phone menu replacing the history back arrow, "Search Kymo" palette with events and role pages, generic 404, sign in page wording, truthful registration messages (lib/platform.ts registrationStatus), Read more cue, Browse events on the empty home page, phone friendly Users/Monitor/Operations, scroll cue on wide tables, route level code splitting (entry 775 KB to 271 KB), request log written by a background batch writer

- [x] Second UX audit: organizer contact setting (GET/PUT /admin/contact, public in GET /registration) shown on event and sign in pages, live events shown as cards on an empty home page, every event card ends with View event, no duplicate Sign in in the phone menu, far future dates read No deadline, first column of wide tables stays put, Operations section links and a separated maintenance block, local VPN address labelled

- [x] Third audit (browser E2E): correct flags masked in the staff submission list with an audited Reveal (GET /admin/events/{id}/submissions/{sid}/value), admin Create account (POST /admin/users, temporary password shown once), failed sign in reads Username or password is incorrect, instance table names owner, team and challenge, Rank label, one Profile heading, Mark as playing keeps the dialog open, download confirmations, loud warning when the VPN address is loopback, contact field no longer shown twice

- [x] Retest fixes: Users page text points to Create account, roster refusals name the event and why (plus notes on the event page), a failed board refresh no longer closes an open challenge (test waits for the real 20 second refresh), a tournament's event follows its status (migration 0021), VPN lab owners are named, solved instance policy written down
- [ ] Deployment: set KYMO_VPN_HOST to a reachable address and run a real two machine OpenVPN test (the one open release blocker)

- [x] Compact phone (320px): dialog header actions drop under the title on a phone, palette help row wraps, page header fits; browser test checks pages and dialog geometry at 320px

- [x] Match result dialog: score first, live row that does not wrap, forfeit and schedule folded into sections (schedule opens when set), buttons never wrap their label
- [x] Test deployment at https://thiebou.okymi.org (Caddy in a container on 80/443 with the old csoc-report certificate volume, Kymo as a systemd service on 127.0.0.1:8080, no instances or VPN)

- [x] Score over time chart on the event scoreboard (GET /events/{slug}/scoreboard/timeline, kymo_jeopardy::progression, web ScoreChart)
- [x] CI fixed (a flaky cargo test was a real SQLite locking bug, see MEMORY) and now also runs fmt and the browser tests; release workflow publishes a tarball on a v* tag

- [x] Separate lab host: kymo-lab crate (server, binary, RemoteRuntime client with certificate pinning), installer and systemd unit, manifests, admin API and Lab hosts page, per event choice, Operations health, README guide and API reference, release ships a lab tarball. Proven on two machines (local platform in `labs` mode, remote Debian lab host installed by the installer)



1. [x] Configurable permissions, step 1: admin editable role/permission matrix for the built-in roles (player, referee, monitor), stored in the `setting` table as differences from the defaults, enforced by every extractor (including the player routes through `Account<P>`), audited, with an admin page, a `GET /permissions/mine` for the web, and a reset to defaults. Admin and visitor stay locked so nobody can lock themselves out. Tests: kymo-core 9, tests/permissions.rs 8, web 4, e2e 2 (written, not run in this environment)
2. [ ] (not started) Configurable permissions, step 2: custom roles (name, description, own permission set, assignable to accounts), finer grained permissions registered by later features (participants, tournaments, tournament challenges), per event role grants, and web gating driven by the caller's permissions instead of role names.
3. [x] PROMPT P0, part 1: write the tournament challenge rules (assignment per match, round or pool; manual or automatic; challenge count for solo and team; match completion, ties, team submissions, DFIR partial credit) into ARCHITECTURE.md and get them agreed before any code.
4. [x] PROMPT P0, part 2: built (kymo-duel crate, migration 0029, `duel.rs`/`duel_store.rs`/`routes/duel.rs`, engine `set_result_tiebreak`, tournament challenge settings, DFIR items, manual and drawn assignment, answers with partial credit, finalize/restart, roster fill from registrations, player match view, organizer match section, tests: kymo-duel 5, engine 1, tests/duel.rs 1). Event export/import still covers Jeopardy events only, so tournament challenges are not in the bundle yet. Instance challenges were added to matches in the challenge parity step below
5. [x] PROMPT P1: event state and schedule consistency (migration 0030: registration policy and organizer switch, early start flag, reopen, frozen archive, schedule validation, paused shown on tournaments, bracket saves no longer undo pause/end/registration; rules in ARCHITECTURE; kymo-core policy boundary test). Server and browser boundary tests for these paths are not written yet
6. [x] PROMPT P1: admin managed participants (POST/DELETE /admin/events/{id}/participants, GET .../candidates; solo adds an account, team adds an existing team without touching its members; mode, duplicate and team-size checks; audited; refused for ended or archived events; removal keeps all history, ends running instances and is spelled out in the confirm dialog). Works for Jeopardy and tournament events alike, solo and team (tests/participants.rs, 2 tests)
7. [x] PROMPT P1: tournament administration moved into /admin/events/:id (new Tournament tab: rename, color, duplicate, backup, reset, delete, roster and start; Challenges tab and settings for challenge matches); /t/:slug keeps viewing, player matches, referee and admin scoring and shows a Manage tournament link for admins; create and import land on the admin page; event and tournament name and description are kept in step both ways. Browser specs for rename, color and duplicate were updated but not run here. Left on /t/:slug: Embed, Stage mode, calendar, bracket image (public tools), and score entry
8. [x] PROMPT P2: Ladder points-over-time graph (`GET /ladder/timeline`, `LadderChart`): team selection, readable totals, tooltips, and the same data as a table; history rules and the by-name identity rule are written in ARCHITECTURE and on the page
9. [~] Gaps from the feature review. Done: scoreboard freeze (migration 0031, setting on the event, banner, staff see live, lifts at the end) and Jeopardy scoreboard CSV. Still open, in this order: per instance dynamic flags, announcements, password reset by email, 2FA for staff, Prometheus metrics, OpenAPI spec

## T-003 Done (challenge parity)
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] The same challenge types in Jeopardy and tournament events (PROMPT updated): DFIR questions in Jeopardy with partial credit on the board (migration 0031), instance challenges and files in tournament matches, one authoring dialog (flag, instance, DFIR, files) for both, instance host and network mode for both, bundles keep DFIR. Tests: tests/dfir.rs. Not covered by a test: an instance started from a tournament match (needs a container runtime). Still Jeopardy-only: hints; tournament challenges are not in event bundles

## T-004 In progress (dynamic flags, multi flag, Responder and Verifier)
- Status: doing
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
Spec: `docs/DYNAMIC_FLAGS_AND_RESPONDER.md` (Part A flags, Part B Responder). Dev toolchain: cargo runs in the `kymo-kymo` image, see MEMORY.
- [x] A1 `kymo-jeopardy::dynamic`: generate prefix + random hex + closing, shape validation, weighted point split, hint cost charge (11 tests)
- [x] A2 migration 0033 (flag_mode, multi_flag, responder, challenge_flag, instance_flag, flag_solve, submission.flag_id, instance.endpoints, instance.verifier_ip) and `challenge_store` (FlagSet validation, apply with the edit lock, labels only after a run or solve)
- [x] A3 admin API (`flag_mode`, `responder`, `flags` on create and update, flags in the list and detail) and event bundles (keys written only when used)
- [x] A4 instance start: `run_flags` generates the run's flags, `free_lab_ips` allocates the machine and Verifier addresses, flags and `verifier_ip` go to the lab host through `InstanceRuntime::start_with`, endpoints stored. Needs a lab host and, for a Responder, the VPN
- [x] A5 submission: single dynamic flag, several flags with partial credit, sharing alert (audit action `flag_shared`), hint cost taken from the awards in order, board pseudo challenges (FLAG_BASE), the multi flag challenge is solved with its last flag
- [x] A6 player views: `flags_total`, `flags_found`, `responder` on the challenge list, `flags_found/total` on the submit answer, `endpoints` on the instance view (10 integration tests in tests/dynamic_flags.rs)
- [x] B1 lab protocol and injection: `CreateRequest.flags`, `LabPlacement.verifier_ip`, `InstanceInfo.ip/endpoints`, manifest `inject` (env for containers, SSH files for VMs via russh, key preferred over password) and `verifier` blocks, `inject::plan_flags`, readiness gating (`pending`, status `starting`, `InstanceRuntime::ready`), version gate (workspace is now 0.4.0, platform refuses flags on older lab hosts). Tests: lab/tests/ssh.rs (7, real in process SSH server), lab/tests/flags.rs (6), inject unit tests (7)
- [x] B2 `kymo-verifier` crate (definition, runner for bash/python/exec, session, web service; 25 tests plus template tests) and the Verifier container on the lab host: `InstanceRuntime::start_verifier` (Docker: read-only root, no caps, definition mounted read-only, run description in the environment), `Record.verifier`, endpoints in the instance record, `GET /v1/instances/{id}/verify-log`, removal with the instance and orphan sweep, lab address validation. Kymo allocates `verifier_ip` like an instance address (tests/vpn.rs end to end: dynamic flag, Responder, refusals)
- [x] B3 `kymo-lab check` (inject and verifier problems, password file mode warning) and `kymo-lab verifier test DIR --target IP`, `deploy/verifier/Dockerfile`, installer (builds the Verifier image, tighter manifest modes, verifiers and keys directories, lab network firewall unit), release packaging, sample manifests (dynamic-flag, boot2root, responder), Verifier template and JSON Schema (`docs/schema/verifier.schema.json`)
- [x] C1 web: New challenge modal reordered (Basics, Instance, Flag(s), Points, Availability) with flag mode, number of flags, flag rows (name, label, prefix or value, random length, closing, weight, points share, example flag), Responder toggle and a copyable lab manifest block; `lib/flags.ts` (10 + 8 vitest); player flag box gets the `found/total` chip (theme colours) and per flag messages; instance panel shows Machine and Verifier rows; Instances tab Details dialog (run flags, audited, and Verifier runs); admin endpoints `GET /admin/instances/{id}/flags` and `/verify-log`
- [x] Player header status: a VPN pill (green Connected, grey Not connected, hidden until the player has a profile, polled every 5 s) and a pulsing instance icon (the player's one active instance, any event; opens its challenge via `/e/{slug}?challenge={id}`). Backend: `Gateway::connected` (OpenVPN management `status 2`), lab host `GET /v1/vpn/connected`, Kymo `GET /vpn/connection` (3 s cache per host) and `GET /me/instance`. The "Your private network" description text is gone. Tests: `tests/vpn.rs` (two), `parse_connected`
- [x] Docs: README sections (dynamic flags, several flags, Responder and Verifier), lab env example, spec marked implemented
- [x] Flag sharing rule per event (migration 0035, `sharing.rs`): submitting a flag generated for another player counts a strike; the first `sharing_warnings` (0 to 10, default 1) only warn, then the event's `sharing_action` applies: `off`, `manual` (audit `flag_sharing_review`) or `auto_ban` (default, via `monitor_alerts::ban_player`). The submit answer carries `sharing` (status warning, reported or banned), the challenge dialog shows it, and the Scoring settings form has the two fields. 2 integration tests in tests/dynamic_flags.rs; kymo-server suite green (demo and hundred team tests skipped), clippy and tsc clean. Not looked at in a browser
- [ ] Not run in this environment: Playwright e2e (needs Chrome), a real VM injection over SSH on a lab host, the Verifier image build and container start with a real Docker daemon, the firewall rule on a real host. The existing e2e selectors (`Flag` label exact) were kept
- [x] Containers that need a real login: manifest `cap_add` (allowlist of Docker's default capabilities) and `no_new_privileges`, applied per image by the Docker runtime (`kymo_instances::Hardening`), `kymo-lab check` warning, example manifest with comments, README section
- [x] Tournament challenges can use dynamic flags and Responder (server gate lifted, `duel::submit` judges against the side's own run through `submit::judge_dynamic`, editor shows Flag mode and Responder). Several flags in a match (migration 0036, `duel_answer.flag_id`, one unit per flag, a flag's weight is its points, default 1; the challenge is worth their sum; `flags` found/total in the match view; test `several_flags_score_one_by_one_in_a_match`). Ties keep the existing rule (first to reach the score, then the organizer decides). Sharing strikes are not applied in matches. Clippy clean, duel tests pass; not run in a browser
- [ ] Later: container file injection, QEMU guest agent method, dynamic and several flags in tournaments, more bundled languages for checks
- [x] Challenge editor: a Delete (trash) button next to Publish or Retire. Disabled with the reason for a published challenge or one with solves, a two step confirmation otherwise; the server rule (no solves) is unchanged (`web/src/pages/admin/ChallengeEditor.tsx`)
- [x] Optional challenge author (migration 0042, `author` on the admin and player challenge, in event bundles): an input in the challenge editor and a "Created by" line in the challenge dialog; empty means nobody is credited. The machine hint ("Every port is open: scan it, nmap ...") is removed from the instance panel
- [x] Challenge descriptions accept Markdown (headings, bold, italic, code, fenced blocks, lists, quotes, rules, http/https/mailto links). A small dependency free reader builds React elements, so no raw HTML, scripts or remote images (`web/src/lib/markdown.ts`, `components/Markdown.tsx`); a plain description looks as before
- [x] Browser tab icon on the Appearance page: the Kymo icon, the same image as the logo, or a separate upload (PNG, JPEG or WebP up to 60 KB, like the logo). Saved in the appearance row (`favicon_source`, `favicon`, no migration); the server puts it in the first paint and replaces the built-in links, and the page swaps it live

## T-005 Todo
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Merge `origin/update` into `main` as 0.4.0, preserve challenge-level lab placement, reconcile migrations 0028 through 0034, and reinstall the platform, lab host and Verifier from the local release build
- [x] Register the Kymera appliance on the local lab host as VM artifact `kymera`; extract its compressed VMware disk, prepare the qcow2 base with KVM, and verify the lab service
- [x] Configure Kymera with two per-instance dynamic flags: inject `user` into `/opt/kymera/user.txt` for the Alpine container bind mount and `root` into `/root/root.txt` on the VM. Refreshed the lab image from the clean VMware disk and verified both paths through a disposable KVM instance
- [x] Reduce the Kymera appliance's unintended network exposure: bind Next.js to `127.0.0.1:3000`, keep nginx as the only public web entry point, and replace the TLS certificate with a minimal `kymera.ndh`-only subject/SAN. Rebuilt the VMware source and lab QCOW2, then verified ports, TLS metadata and dynamic flags on a disposable KVM instance
- [x] Fix the deployed VPN TLS timeout caused by two gateways claiming UDP 1194 on the same host: keep the lab-host gateway on 1194 and move the platform-local gateway to 1195. Recreated both containers and verified a player completed TLS 1.3, negotiated AES-256-GCM and received its fixed tunnel address
- [x] Virtual machines on lab hosts (QEMU/KVM, OVA and disk images, overlays, readiness from QEMU, console screenshots), proven with VulnHub's Gaara and doubletrouble through a platform
- [x] Lab hosts: the VPN gateway on a lab host (per host authority, remote gateway driven over the lab API, VPN-only lab hosts, VM ports relayed onto the lab network, installer builds the gateway and opens the lab-to-lab rule, UI per host). Proven with a real OpenVPN client and a container on a rootful engine; the VM path through the tunnel is proven up to the host firewall (see MEMORY) and needs one allow rule to finish
- [x] Machines are machines: a tap on the lab bridge with DHCP, every port open on the address, manifest `display` machine/service, address-only player view; audit with IP for player instance and VPN actions, searchable paged audit viewer, wording and 320px fixes from the retest
- [ ] Lab hosts: several machines per instance on a private network; multi disk images; Windows guest notes
- [ ] Run a VM through a real tunnel end to end once the host firewall allows lab to lab traffic on the VM ports (the installer's rule, or the one in MEMORY)
- [ ] Lab hosts: per event limits per player/team are the platform policy today; a per lab capacity view and instance quotas per event
- [x] Real VPN end to end on the test server (rootful Docker): tunnel, private instance, isolation between players
- [ ] RUN `crates/kymo-vpn/tests/gateway.rs` against a daemon and fix what it finds. Its only real run failed at "the tunnel did not come up" before its logging existed, and later runs were blocked by the permission classifier in this session. Command in README (Private VPN, Verify a setup yourself). Likely cause: the test's client containers need `--disable-dco` (added, not yet run)
- [ ] Measure how many labs one gateway handles (each lab is one interface on the gateway container)
- [~] Per instance random flag (so a leaked flag is not valid for others) and a readiness check before an instance is reported running (see In progress)
- [ ] Scoreboard import for seeding (first provider TBD), then per match result pull, see ARCHITECTURE
- [x] Sample data seed command (`seed-demo`): tournaments and Jeopardy events with challenges, hints, players and solves, idempotent
- [x] A challenge can run on its own lab host, overriding the event's (`PUT /admin/challenges/{id}/lab`, migration 0028, Runs on in the challenge editor)
- [x] Retest fixes: header fits 305 px, tap targets at least 32 px, Duplicate asks before copying
- [x] Public event cards use two columns on desktop and have more padding and larger titles
- [ ] README with quickstart

## T-006 Front page, sign in rule, public scoreboards and rules (2026-11-12)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] `/` is the home page: a default page built from editable texts, or the organizer's own sanitized HTML and CSS (shadow root, no scripts, forms, frames, handlers or outside loads). Signed in players see a greeting, their running instance and their events. Admin editor on the Appearance page (`GET /home`, `PUT` and `DELETE /admin/home`)
- [x] Sign in is required for the whole API and every page except the allow list in `gate.rs` (sign in and up, `/settings`, `/home`, `/public/scoreboards`, team score reports, update pings, and the read only views of events with a public scoreboard). Anonymous answers are reused for 5 s
- [x] `/s/<event>` public scoreboard page; `GET /public/events/{slug}`; tournaments with a public scoreboard stay readable for embed, stage and calendar
- [x] Per event rules (`event_rules`, `GET /events/{slug}/rules`, `PUT /admin/events/{id}/rules`) in a dialog on the event page
- [x] Header and links: Tournaments entry removed, back links go to Events, tournament creation and samples moved to Manage events
- [x] Manage events has one create form: Type picks Jeopardy CTF (players, lab host) or Tournament (format, match, rounds, third place, Import setup); `TournamentCreate` is now `TournamentFields`, `ImportSetup`, `useCreateTournament`. The organizer e2e specs select Type first and use the "New event" label (not run: needs Chrome)
- [ ] Playwright specs still assume the old home page (tournament list and create form at `/`) and were not rerun; update them when e2e can run
- [x] Make the VPN port collision impossible to miss: `install-lab.sh` keeps 1194 on a separate machine, auto-picks the next free UDP port on a shared host (fresh install and re-run/upgrade, persisted to `lab.env`), and fails on an occupied explicit `--vpn-port`; `DockerGateway::ensure_running` now errors if the running gateway does not publish the configured UDP port. Unit, fmt, clippy and workspace check pass

## T-007 Monitor: live graphs and attack alerts (2026-11-12)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] `kymo-monitor::detect` (pure): six detectors (scan, admin probe, attack strings, scanner tool, brute force, flood), per detector settings, percent decoding for double encoded payloads. 8 unit tests
- [x] Migration 0036: `request_log` gets query, user agent and a staff flag; tables `detector` (the organizer's changes only) and `alert`
- [x] `monitor_alerts.rs`: `run_once` every 30 s (alerts, auto-ban of signed in players at the ban level, expiry of temporary player bans), series, hot lists, heat map; routes under `/admin/monitor`; 6 integration tests in `tests/alerts.rs`
- [x] Web: Live and Alerts tabs on the Monitor page, SVG charts (no library), alert dialog, detection settings, badge in the account menu
- [x] Fixed: a temporary ban of a player never lifted the account's banned flag
- [ ] Players scanning the lab host from inside the VPN (needs lab host counters, separate step)
- [ ] Not looked at in a browser; no Playwright spec for the new tabs

## T-008 Organizer console, delivery-aware challenge editor, event readiness (2026-11-17)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Fixed after the merge: two migrations were numbered 0034; the monitor one is now `0036_monitor_alerts.sql` (the deployed 0.4.0 order 0028 to 0034 is unchanged, 0035 flag sharing, 0036 monitor)
- [x] Organizer door: `POST /admin/auth/login` (`routes/organizer.rs`, open in `gate.rs`): username + password for an account that is not a player, or an empty username for the organizer password. Wrong password, unknown name, banned and player account give the same 401; shares the IP throttle; every success is audited as `organizer_login`. Test in `tests/permissions.rs`
- [x] Web: the console lives under `/organizer` with its own shell (`components/organizer/`), sign in page (`/organizer/login`: Account, Password, Referee token), guard (`RequireStaff`, a player is told so instead of looping), overview, and a menu built from `/permissions/mine`. Old addresses (`/admin/*`, `/monitor`, `/settings`, `/tokens`, `/login`) redirect (`lib/organizer.ts`). The player header has one "Organizer console" entry for staff. e2e specs got the new sign in steps (not run)
- [x] Challenge editor split into `pages/admin/challenge/` (`draft.ts`, `DeliverySection`, `FlagRows`, `Extras`, `parts`). Delivery is chosen first: Flag only, Container (Docker or Podman), Virtual machine (OVA, qcow2, VMDK). A lab host's artifacts are listed with their runtime; a machine takes the manifest's CPU and memory; manifest flag names are suggested and a flag the manifest does not deliver is flagged. Pure rules in `lib/delivery.ts`
- [x] `GET /admin/lab-choices` and `GET /admin/lab-choices/{id}/artifacts` (needs only ManageChallenges, no addresses or tokens); `ArtifactInfo` gained `cpu_millis`, `memory_mb`, `pids`, `flags`, `verifier`, `display`
- [x] Event page tabs: Overview (state and "Before it goes live" checklist, `lib/readiness.ts`), Settings (details, scoreboard, rules), Challenges, Participants, Submissions, Infrastructure (host, network, flag sharing), Instances
- [ ] Not looked at in a browser; no Playwright spec for the console, the delivery cards or the checklist
- [ ] `InstanceHost` and `NetworkMode` still read `/admin/labs` (settings permission), so an event manager without it sees an empty host list

## T-009 Audit round: leaks, monitor, event views (2026-11-17)
- Status: todo
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Fixed: a signed in player could read a draft event's rules and summary (`/events/{slug}/rules`, `/public/events/{slug}`) and every page of a draft tournament (list, bracket, activity, calendar, update stream). One check, `auth::sees_drafts` (organizers and referees only); tests in `tests/gate.rs`, and `tests/api.rs` publishes its tournaments with `open_all` before reading as a player
- [x] Fixed: with instances switched off, the player instance list answered 503 and every polling page raised the monitor's "Server errors". It answers an empty list now; starting an instance still says why it cannot
- [x] Monitor: the request log has a `min_status` filter; the Server errors card opens the failing requests
- [x] Events list: filter by Live, Upcoming, Drafts, Finished with search (`lib/eventFilter.ts`), live events first on the player's Events page too; the challenge table has a Type column (`challengeType`); a running event shows "Right now" instead of the go-live checklist; the console overview lists what needs attention (open alerts, unreachable lab hosts)
- [x] Challenge editor: required fields stay quiet until Save was tried; machine hints no longer claim a manifest when none is known; a link to add a lab host
- [x] Reviewed and found sound: flag matching (anchored linear time regex, constant time compare, format mismatch is not an attempt), home page HTML/CSS sanitizer (every payload tried was removed or refused), attachment downloads (attachment disposition, nosniff, cleaned names), CSV export (formula characters escaped), response headers (CSP, frame, nosniff), SQL (parameters only; the two `format!` queries use constant table names)
- [ ] Coding challenges (submit code, run it against tests) do not exist. A judge executes untrusted code, so it needs its own sandbox design (no network, CPU/memory/time caps, one disposable container per run on a lab host); do not add it as a flag variant
- [ ] Patch challenges are the Responder with a Verifier (scripts written by the organizer); there is no diff or patch upload
- [ ] The demo data has no instance, multi-flag, dynamic-flag or Responder challenge (they need a container runtime), so those are covered by tests only

## T-010 Dynamic flags for every delivery, coding judge (2026-11-17)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Dynamic flags without an instance (migration 0037, `participant_flag`): a value is made for a participant the first time a template file is rendered for them and kept; checking (`flag_set::run_values`) and sharing detection (`owner_of_value`) read runs and participant flags together. The flag settings lock once any participant holds a flag
- [x] Template files: a text attachment uploaded with `?template=true` has `{{flag}}` / `{{flag:name}}` replaced per player at download (`kymo_jeopardy::template`, pure, tested). Checked at upload: challenge must be dynamic, file UTF-8 under 1 MB, every named flag must exist, at least one token. `GET /admin/attachments/{id}/preview` shows it with made-up flags. Bundles carry the `template` flag
- [x] Editor: dynamic mode for every delivery; a copy-ready template panel per delivery (flag-only file, container manifest and entrypoint, VM manifest with SSH delivery and command delivery, Responder verifier) in `lib/flagTemplates.ts`; go-live check blocks a dynamic, instance-less challenge with no template file
- [ ] Multi-question (DFIR) challenges have no dynamic answers: each question's answer is static. A question answer that names a flag (`{{flag:name}}`) would need flag rows on a DFIR challenge, a change to `run_item` and the item editor
- [x] Coding challenges (see below). Earlier note: `kymo-instances::oneshot` (`Job`, `JobRunner`, `FakeJobRunner`) and a hardened Docker runner (`DockerRuntime::run_job`: no network, read only root, all capabilities dropped, no-new-privileges, memory/CPU/pids/file size/open files limits, tmpfs, killed on time or output limit, always removed, orphans reaped by label) exist and compile; the judge itself (manifest `judge` block, `kymo-lab` endpoint, challenge kind `code`, player and editor views) is not written yet

## T-011 Coding challenges, lab host clarity, views (2026-11-17, later)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Coding challenges end to end: `kymo-instances::oneshot` + `DockerRuntime::run_job` (hardened one-off container; the output stream is dropped before kill or removal, or the daemon stalls), `kymo-lab::judge` (manifest `judge` block, compare modes, compile then run, a resource failure ends the run), `POST /v1/judge` on the lab host, `code.rs` and `routes/code.rs` on the platform (config, one run at a time per participant, compile errors cost no attempt, hidden tests never leave the server), challenge kind `code` (stored as `flag` plus a `challenge_code` row because the `kind` column has a CHECK), bundles carry the tests, publishing needs tests, the flag endpoint refuses a coding challenge (its placeholder flag must never solve it)
- [x] Tested for real: `crates/kymo-lab/tests/judge_docker.rs` (fork bomb, memory hog, endless loop, output flood, no network, read only filesystem, runs as nobody, no leftover container) and a live lab host with a Python and a C++ language, a real player run and a real compile error
- [x] Lab host clarity: README table "What each kind of challenge needs", Coding challenges section, `lab/judge/*/Dockerfile`, `deploy/lab/manifests/judge-*.json.example` (checked by `tests/examples.rs`), `kymo-lab check` lists languages and warns about a manifest whose image is not on the machine, the Lab hosts page lists what each challenge type needs and marks language manifests; a language manifest needs no port
- [x] Views: one `EventCard` for the player list, home, scoreboards and the organizer list; event lifecycle stepper with ordered actions; ladder with the ranking first; event leaderboard with a podium, progress bars, your row marked and the challenge grid on request; charts scale their height with their width (`chartHeight`)
- [ ] Responder challenges were not changed in this round
- [ ] Coding challenges: no local judge on the platform server (a lab host is required), no partial credit, no custom checker or interactive problems, languages are per image
- [ ] Not looked at in a browser: the coding panel for a player, the editor's Coding section, the Lab hosts page help, the C++ run in the UI (all exercised through the API and unit tests)
- [x] Monitor Live tab: charts drawn at real pixel size (taller, readable text), whole-number axis ticks (`countTicks`), drag on any chart to zoom (shared window across the charts, zoom in, out, reset, the stat tiles follow it; `cropSeries`, `scaleWindow`, `windowOf` in `lib/monitorCharts.ts`), Requests and Response time at full width, the explanatory sentences removed

## T-012 Punishing cheaters, audit (2026-11-17)
- Status: done
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] A ladder of sanctions for flag sharing: warn, then disqualify from the event (`event_participant.disqualified_at`, migration 0039: off the scoreboard, their solves no longer count for anyone's dynamic points, no more submissions, the account is untouched; a team is disqualified as a whole), then ban the account. The event's rule has a new option "Warn, then disqualify from the event" (`SharingAction::Disqualify`)
- [x] Organizer Integrity tab on a Jeopardy event: players with strikes, where, standing (Warned, Disqualified, Banned); Forgive, Disqualify (with a reason), Reinstate, Ban account. API `GET /admin/events/{id}/integrity`, `POST /admin/events/{id}/disqualify`, `DELETE .../disqualify/{user}`, `DELETE .../strikes/{user}`, all behind the moderation permission and audited
- [x] Audit tab: readable action names with a category marker (`lib/audit.ts`), targets in words; fixed a Rust debug string ("Some(1)") written as the detail of lab host changes
- [x] Copy detection for coding challenges: `kymo_jeopardy::similarity` (comments, spacing, names, numbers and strings ignored; runs of five tokens compared; programs under 40 tokens never compared), run when a solution is accepted against the latest accepted solution of every other participant (migration 0040, `code_match`); the Integrity tab lists pairs at 85% or more, with Compare (both sources side by side) and Dismiss
- [x] A disqualified player is told on the event page (`disqualified` on `GET /events/{slug}`)

## T-013 Responder review (2026-11-17)
- Status: todo
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- Reviewed and found sound: the flag is held by the lab host and released only when every check passes, definitions are read only and validated at start, players never see script output, the organizer has the Verifier log, a Responder takes two private addresses, the Verifier page is themed and accessible
- [x] Per-check `hint` in the Verifier definition (shown only while a step is failing, validated, in the schema, the template and the design doc); the Verifier page shows "N of M fixed" with a progress bar and the hint
- [x] Responder defaults to a per-player flag (a static flag is the same for everyone, so the first player to pass could share it): `applyResponder` makes it dynamic on the accepted prefix and suffix, the editor warns when it is static, and the flag box says "Paste the flag the Verifier shows"
- [x] Go-live check: a published Responder needs the event on the private VPN with a lab host, instead of failing when the first player presses Start
- [x] Replaced a static string-interning cache in the Verifier session with plain strings
- [ ] An organizer cannot try a Responder as a player from the console; `kymo-lab verifier test` against a running machine is the only way to rehearse the checks
- [ ] A hint is all or nothing; there is no progressive reveal

## T-014 Sandbox escape review (2026-11-17)
- Status: done
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- Probed from inside real submissions and a Verifier-style container: no mount, namespace, bpf, ptrace or kernel-module syscall works; /proc/sys, /sys and cgroups are read-only; no device nodes; /tmp is noexec; no host processes, Docker socket or setuid binaries; only `lo` (judge) and no host gateway reach (Verifier network). Memory, fork, disk, fd and output floods are all contained with the right verdict and no container left behind
- [x] Judge and Verifier: private IPC (judge has none), small /dev/shm, `/tmp` now `noexec,nosuid,nodev` on the Verifier too
- [x] Live test `the_program_is_isolated_from_the_host_and_cannot_run_what_it_writes`; the leftover-container test waits for the label to drain instead of racing the other tests
- [x] Judge seccomp: Docker's default profile minus `ptrace`, `process_vm_readv`, `process_vm_writev` and the odd `personality` values (`crates/kymo-instances/src/profiles/judge-seccomp.json`); the live test proves they are denied
- [x] `KYMO_LAB_JUDGE_RUNTIME` runs submissions under gVisor `runsc` or Kata instead of sharing the host kernel (name validated; off by default; not exercised here, no such runtime installed)
- [x] Mount path: the default judge root is generic and the README says to keep it so; copying files in instead of bind mounting was rejected, because extracting a tar produced by an untrusted compiler would open a worse hole than the path leak

## T-015 Release 0.5.0 (2026-11-17)
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] Merged `origin/update` (dynamic and several flags in tournament matches): its migration is now `0041_duel_flags.sql`, its editor changes ported into the split editor (`draft.ts`, `FlagRows.tsx`), its duel tests pass
- [x] Coding challenges need a lab host of 0.5.0 or later; a failed run on an older one says so (`labs::judge_version_hint`)
- [x] Fixed: the console nav and the event filter widened the page on a phone; anonymous answers were served stale after a change (the public cache is cleared on every notify)
- [x] e2e specs brought up to date with the organizer console, the Infrastructure tab, the sign-in gate and the redesigned cards; all specs pass locally on Chromium

## T-016 Documentation and manifests (2026-11-17, 0.5.1)
- Status: done
- Type: docs
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] README is now the front door: what Kymo is, a start-here table, grouped features, quickstart, running a tournament and a Jeopardy event, configuration. The long material moved to `docs/CHALLENGES.md` (coding, dynamic flags, Responder, integrity), `docs/LAB_HOST.md` (instances, lab host, VMs, manifests, lab API) and `docs/OPERATIONS.md` (monitor, deploy, Docker, backups, VPN). Every Markdown link and anchor was checked
- [x] All sample manifests carry a `_comment` saying what they are for; `vm-example` shows `disk`, `nic`, `firmware` and `display`; two new tests keep it that way (every `Manifest` field appears in an example, every example explains itself)
- [x] `deploy/lab/lab.env.example` and `deploy/kymo.env.example` list every variable (judge, name prefix, VPN directory and bind options, backups, VPN ranges); the lab host guide table matches
- [x] Release archives include the guides; messages that said "see the README" point at the right guide

## T-017 Sample manifests index (2026-11-22)
- Status: done
- Type: docs
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] `deploy/lab/manifests/README.md`: a table of every sample manifest, what each is for and its runtime, and a note that a Windows virtual machine example is not available yet
- [x] A Windows `.ova` sample manifest: WinRM delivery (NTLM, password or NT hash), `windows-winrm.json.example`. Untested against a real Windows machine; tested against a stand-in

## T-018 Configurable start budget (2026-11-22)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] `max_starts` (starts plus restarts a participant gets on a challenge) is now an event-wide
  default (`event.max_starts`, default 5) with a nullable per-challenge override
  (`challenge.max_starts`); previously it was the single hardcoded `Policy::default()` value (5)
  for every challenge on every event, with no way to change it short of editing code and
  redeploying
- [x] First built on `event_jeopardy.max_starts` (migration `0043_max_starts.sql`), matching the
  precedent of `rate_max_attempts`. Moved to `event.max_starts` once it became clear that gated it
  to Jeopardy events: `/admin/events/{id}/jeopardy` (`get_settings`/`put_settings`) refuses a
  tournament event server-side (409 "this is not a Jeopardy event"), so an `event_jeopardy` row,
  and the default it would carry, could never exist for one. Since 0043 was already applied to
  the dev database with that content, it was left as it was committed; `0044_max_starts_on_event.sql`
  adds `event.max_starts`, backfills it from any existing `event_jeopardy.max_starts`, and drops
  the column from `event_jeopardy`. A new `PUT /admin/events/{id}/max-starts` (`events.rs`,
  mirroring `set_network_mode`) sets it for either event kind
- [x] `instances::max_starts()` resolves the challenge's own override, else `play.event.max_starts`
  (no DB round trip: `Play` already carries the `EventRow`); `begin()` builds a per-call `Policy`
  with that value, `view()`/`current()`/`stop()` report it as `starts_max`. Stopping an instance
  still spends no budget either way
- [x] Admin UI: "Instance start limit" in the event's Infrastructure tab (shown for every event,
  not only Jeopardy); "Start limit" on a challenge's Delivery section (empty follows the event
  default)
- [x] Carried through the event bundle export/import format (`ChallengePart.max_starts`,
  `#[serde(default)]` so older bundles without it still import)
- [x] `cargo test -p kymo-server`, `cargo clippy -p kymo-server -p kymo-instances --all-targets -- -D warnings`, `tsc -b` and `npx vitest run` all pass. `the_start_budget_default_is_not_gated_to_jeopardy_events` proves a tournament event can set it while `/jeopardy` still refuses it; `the_start_budget_follows_the_events_default_unless_the_challenge_overrides_it` covers the override resolution; `the_start_budget_is_enforced_and_failed_starts_are_free` now sets its budget through a per-challenge override instead of the old fixture-level `Policy.max_starts`, which no longer drives this
- [ ] No admin action yet resets or grants a specific participant extra starts on a challenge they have exhausted; raising the event or challenge limit helps everyone, not just them
- [ ] A tournament challenge needs a scheduled match assigned to it before any player can start its instance (`duel::player_gate`, pre-existing, unrelated to this change): not exercised end-to-end here, only the settings endpoint itself

## T-019 VPN panel collapsible (2026-11-22)
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06

- [x] `VpnPanel` (player event page) shows only the shield icon, "Your private network" and a chevron; the steps, profile download and status open/close on click (`aria-expanded`, collapsed by default). Content stays mounted (`hidden`), so a download in progress and its messages survive a collapse. Not type-checked or run here (web deps live in the dev container): run `tsc -b` there.

## T-020 Lab installer installs Docker and QEMU (2026-11-22)
- Status: todo
- Type: docs
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet

- [x] `deploy/lab/install-lab.sh` detects Debian/Ubuntu/Fedora/Arch from `/etc/os-release` (`ID`, `ID_LIKE`), installs Docker when the `docker` command is missing (`docker.io` / `moby-engine` / `docker`, enable + start, creates the `docker` group) and QEMU+OVMF+tar for VMs by default; `--no-docker-install`, `--no-vm` opt out, `--with-vm` kept as a no-op. Loads `tun` (persisted in `/etc/modules-load.d/kymo-lab.conf`); rootless Docker drops the `vm` runtime with a message
- [ ] Only `sh -n` syntax-checked: not run on a real Debian/Ubuntu/Fedora/Arch machine. Rocky/Alma (ID_LIKE contains `fedora`) would try `moby-engine`, which RHEL repos lack
- [x] Corrected: Docker now comes from Docker's own apt/dnf repository on Debian/Ubuntu/Fedora (distro package as fallback), Arch uses its `docker` package; base tools (curl, openssl, ss, iptables) installed when missing. Still untested on real machines, and SELinux (Fedora) and firewalld port opening are not handled: the installer only prints the ports to open
- [x] Installer assumes a bare host: `need CMD DEB FED ARCH` verifies/installs ~20 programs (curl, openssl, tar, ip, ss, modprobe, useradd/usermod/groupadd, runuser, kill, awk, xargs, iptables, journalctl...), CA certs, empty Arch db sync, `hostname` dependency removed, SELinux `restorecon`, firewalld/ufw port opening (closed again by --uninstall). Verified only by `sh -n` and a stubbed `need`; no real Debian/Ubuntu/Fedora/Arch run yet. Needs systemd: not installable, it dies with a message
- [x] Installer: with SELinux enforcing and the VPN on, adds `KYMO_LAB_VPN_BIND_OPTIONS=z` to lab.env (the gateway container otherwise cannot read /vpn and loops with "server.conf is missing"), restarts the service and removes the stale gateway container. Found on a real Fedora lab host; fix confirmed there only after the user applies it

## T-021 Verifier runs kept by the platform (2026-11-23)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet

- [x] Migration 0045 `verify_run` (instance_id, at, millis, passed, total, checks JSON; UNIQUE (instance_id, at); cascades with the instance). `verify_store.rs`: `parse_log` (skips malformed entries, unknown state reads broken, ids and details cut), `archive` (INSERT OR IGNORE, idempotent), `list`, `summaries` (runs, latest passed/total, first all-green time)
- [x] `instances.rs`: `archive_verify_log` (best effort, only for a run with `verifier_ip`, a lab host and a handle) is called in `end_run` before the container is stopped (covers stop, expiry, event end, retire, restart, admin stop), when a run is found exited, on every reaper pass for live runs, and when an organizer opens the log. `GET /admin/instances/{id}/verify-log` now reads the platform copy (404 only when there is no Verifier and nothing stored). `GET /admin/events/{id}/instances` gains `verify` per run
- [x] Web: Verify column in the admin Instances table, `passed/total` in each log entry, the log works after the instance ended
- [x] `cargo test -p kymo-server` (all 17 unit and every integration file, including the new `verifier_runs_are_kept_by_the_platform_and_read_after_the_instance_has_ended`), `cargo clippy -p kymo-server --all-targets -- -D warnings` and `tsc -b` pass. `vitest` and the other crates were not run
- [ ] Not exercised against a real lab host and Verifier: the test inserts runs through `verify_store::archive` (the lab call itself is the existing `verify_log`). Runs made before this migration are not recoverable. The event export bundle does not include them

## T-022 Challenge prerequisites (2026-11-25)
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] `challenge.requires_challenge_id` (migration 0042, nullable, `ON DELETE SET NULL`), off by default; `challenge_store::check_parent` refuses a parent from another event, a challenge requiring itself and any loop (walks the parent chain, bounded), on insert, update and bundle import (`set_parent`)
- [x] Jeopardy: `submit::open_for_play` is async and refuses a locked challenge (flags, DFIR answers, hints, instances, code runs), `blocking_parent` names the parent only when players can see it; the board sends `status: "locked"`, `locked` and `requires` and blanks description, hints, files, questions and code; downloads are refused while locked; a solved challenge is never locked
- [x] Tournaments: `duel::Eval` knows the parent pairs that are both in the match, `blocker`/`locked` per side, `reachable` keeps a child with a dead parent from holding the match open, `require_open` in submit and `player_gate`, the match view carries `locked` and `requires` per side and hides what a locked challenge asks
- [x] Web: *Unlocks after* select in the Availability section of the challenge editor (`parentChoices` hides self and descendants), "after X" under the title in the admin table, locked cards and dialogs on the Jeopardy board and the match page; bundles export and import `requires` by title
- [x] Tests: `jeopardy.rs::a_challenge_locked_behind_another_opens_once_the_parent_is_solved`, `duel.rs::a_locked_challenge_opens_in_a_match_once_its_parent_is_solved`, `draft.test.ts` (body and parent choices), `platform.test.ts` (`unlockText`); guide section in `docs/CHALLENGES.md`

## T-023 Audit of the 2026-11-22 and 2026-11-23 features (2026-11-25)
- Status: todo
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Reviewed after fast-forwarding `main` to `origin/main` (delete button, optional author, Markdown descriptions, tab icon from appearance, instance start limit, collapsible VPN panel, multi-distro lab installer, Verifier run history) and re-applying the challenge prerequisites on top; migration renamed to `0046_challenge_requires.sql` because `0042` was taken by the author column
- [x] Fixed: `challenge_delete` only looked at `solve`, so a retired tournament challenge could be deleted with its `duel_answer` and `duel_assignment` rows cascading away (match history changed, a waiting match lost a challenge). It now also refuses on `item_solve`, `duel_answer` and `duel_assignment`, each with its own message; `duel.rs` covers a played and an unplayed challenge
- [x] Fixed: the reaper copied every running Responder's Verifier log on every pass with no regard to the host's health, so a dead lab host cost one connect timeout per Responder run every 30 s. `archive_verify_log_from(.., healthy_only)` skips a host whose last health check failed; the copy made when a run ends still tries
- [x] Fixed: the installer asked Arch for `procps-ng` to get `kill`, which util-linux provides there
- [x] Improved: the VPN panel opens on its own until the player has a profile, then folds
- [x] Checked and left as is: the Markdown reader builds React elements only (no raw HTML, link schemes limited to http, https, mailto), the tab icon is validated as a small raster data URI and HTML escaped before it is inlined, `max_starts` is bounded (1 to 1000) on the event and the challenge, the favicon and author are carried by bundles and settings with serde defaults
- [ ] Not run here: the installer on a real Debian, Ubuntu, Fedora or Arch machine (only `sh -n`), a real Verifier archive, and the e2e suite (needs a built `web/dist` and a browser)

## T-024 Code audit round (2026-11-25, later)
- Status: todo
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Route by route: every `/admin` handler and every player action carries a `Require`, `Account`, `Player` or `Official` extractor; the public ones (events, scoreboards, settings, SSE, calendar, login, register) are meant to be. No `unwrap`/`expect` outside tests and startup, dynamic SQL only interpolates constant table names, the custom home page goes through DOMPurify into a shadow root, `pnpm audit --prod` is clean (`cargo audit` is not installed here)
- [x] Checked: `POST /auth/register` is limited by the monitor rule seeded in migration 0018 (20 per address per minute, a ban after 10 strikes), so the old "no per-IP limit on register" note was stale and is gone; a sign-up test from one address confirmed the 429 at the 21st request
- [x] Checked and left as is: token lookup is by SHA-256 hash with expiry and ban checks, the permission matrix cannot drop a locked role's forced permissions (`set_role`, `from_overrides`), an admin cannot change their own role or ban themselves, webhooks have a timeout and follow no redirects, flag judging compares every candidate without an early exit, coding runs hold one `RunGuard` per participant and re-check the solve under the write lock
- [x] `cargo audit` run 2026-12-05: no vulnerabilities; chrono flagged unmaintained (RUSTSEC-2026-0543, no fix) and pin-project-lite 0.2.17 yanked
- [ ] The e2e suite was not run
- [x] `code_quality_analyzer.py` (senior-fullstack skill) run on the repository: it reads TypeScript and Python only. Its nine findings were checked one by one and are false positives (the e2e fixture password in `web/e2e/constants.ts`, a Python `%` format and a shell snippet read as SQL, the SVG namespace and the Verifier template's deliberate plain HTTP to a lab machine); its 20 percent coverage figure counts TypeScript files only
- [x] Playwright e2e suite run against Chromium (the shared config asks for Google Chrome; a local override pointed it at `/usr/bin/chromium`): 61 passed in 4.4 minutes
- [x] Design QA (design-qa skill). Source lint: the Monitor live chart's alert markers (`LiveTab.tsx`, focusable `<g role="button">`) and the command palette input had `outline-none` with no visible focus replacement; both now show one (an accent outline on the markers, an accent underline on the input). The two `<main tabIndex={-1} focus:outline-none>` skip-link targets are kept as they are: they are programmatic focus targets, not controls. Rendered audit of the home, sign-in and organizer sign-in pages at 320 and 1440 px: no contrast, focus, target size or reflow failure; the one "clipped text" finding is the `sr-only` skip link, which is visible once focused
- [x] `routes/challenges.rs::list` no longer looks the parent up twice per challenge: the status is derived from the time and state rules once the lock check has run
- [x] QA pass (senior-qa skill): new e2e `platform.spec.ts::a challenge that requires another one stays locked until the parent is solved` covers the organizer side (Unlocks after, the "after X" note, the parent never offered its own child) and the player side (locked card and dialog without a flag box, the parent's solve opens the child, both flags accepted); 8.6 s, passes against Chromium. Card locators that mention another challenge's title must be anchored (`/^Step one/`), because a locked card's accessible name names its parent
- [ ] Web unit coverage was not measured: no vitest coverage provider is installed and adding `@vitest/coverage-v8` is a new dependency to decide on; the Rust side has no `cargo-llvm-cov` here either

## T-025 Delivery audit (2026-11-25)
- Status: todo
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] CI (`ci.yml`) and release (`release.yml`) reviewed: fmt, clippy `-D warnings`, workspace tests, web type check, unit tests, build and the browser suite gate `main`; a release is cut from the Cargo version with tests run again before packaging. Left as they are
- [x] `Dockerfile`: the server is now built `--locked` like the release, and the image carries a `HEALTHCHECK` on `GET /health` done with bash's `/dev/tcp` (no curl in the slim image). The exact command was run against a live server (exit 0) and a closed port (exit 1)
- [x] `.github/workflows/audit.yml`: `cargo audit` and `pnpm audit --prod` weekly, on lockfile changes and on request, separate from CI so an advisory in a transitive dependency fails the audit run rather than every unrelated change
- [x] Checked and left as is: `compose.yaml` refuses to start without the admin password and keeps data in a named volume; `kymo.service` runs as its own user with `ProtectSystem=strict`, `NoNewPrivileges` and a private tmp; `.dockerignore` keeps `node_modules`, `dist`, `target` and databases out of the build context; reqwest uses rustls with bundled roots, so the slim image needs no CA package
- [ ] The container image itself was not built here (Docker is root only on this host); the two Dockerfile changes are syntax Docker accepts and the health command was tested outside the image

## T-026 First advisory run (2026-11-25)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] The new Dependency advisories workflow failed on its first run with five advisories. Fixed by `cargo update`: ammonia 4.2.5 (mutation XSS in embedded SVG/MathML, RUSTSEC-2026-0533), url 2.5.9 (RUSTSEC-2026-0592), russh 0.65.4 which brings rsa 0.10.0 final (Marvin, RUSTSEC-2023-0071). sqlx moved from 0.8.6 to 0.9.1, which also dropped the sqlx-mysql chain (rsa 0.9.10 and friends) from the lockfile
- [x] sqlx 0.9 refuses a dynamic SQL string unless it is wrapped in `sqlx::AssertSqlSafe`: the 16 sites that build a statement from constants (table names from fixed lists, fixed WHERE fragments, `ops::scalar`) were reviewed and wrapped; the rule is in `docs/RULES.md`. `cargo clippy --workspace --locked -D warnings` and `cargo test --workspace --locked` (618 tests) pass on 0.9
- [x] `.cargo/audit.toml` ignores RUSTSEC-2026-0459 (CVE in the bundled SQLite C library) with its reason: the fix is libsqlite3-sys 0.39 and no released sqlx uses it; Kymo runs only its own parameterized statements against that library. The `chrono is unmaintained` entry is a warning and does not fail the run
- [ ] Drop the ignore when a sqlx release depends on libsqlite3-sys 0.39 or later
- [x] A machine can start connections to its own player (payload download, reverse callback): every lab start now carries a route to the VPN clients' range through the gateway (pinned at lab offset 2 when it joins a lab). Docker machines get it from a helper container, virtual machines from DHCP option 121. Tests: option 121 encoding, route validation on the lab host, the route reaching the runtime, the platform sending the right route per lab. NOT yet shown on a real lab host: run a machine and a VM against a listener on the tunnel address, and check another player's address is still refused.

## T-027 Progress and scoreboard counted in units (2026-11-28)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] One rule for every "done over total": `kymo_jeopardy::units` (a plain flag, coding or Responder challenge is 1 unit, a multi flag challenge 1 per flag, a DFIR challenge 1 per question; done is clamped to each challenge's total). `progress::Counter` applies it to a loaded `Board` over published or retired, released challenges only
- [x] Scoreboard: `total` and `unit` (`flags` or `answers`) on the board, `done` on each row (was `solves`), the matrix `solved` lists challenges with every unit done (DFIR included). Web column is labelled Flags or Answers and shows done/total
- [x] Progress and team progress: `done`, `total`, `unit` and `challenges` (per started challenge: done, total, points so far with partial DFIR answers and flag shares, hints, time), replacing `solved_count`, `total_challenges` and `solves`; DFIR answers and multi flag finds are read from `item_solve` and `flag_solve`, and team members are credited per entry
- [x] Organizer CSV: `rank,name,points,done,total,last_solve_at`
- [x] Points and ranking unchanged. Tests: `tests/progress_units.rs` (2 of 3 DFIR shows 2/3; 2 flags plus 10 answers total 12, 7/12 midway, 12/12 when done; drafts and unreleased excluded; done never above total while solved challenges are hidden and shown again; team breakdown), `units.rs` unit tests including a bound check over constructed shapes, `web/src/lib/units.test.ts`
- [ ] Left as is, to decide: the `most_solves` tie-break still counts board entries, so a finished multi flag challenge counts N+1 there (its flags plus the closing 0 point solve) while a DFIR challenge counts N; and the admin challenge list `solves` counts `solve` rows, so a DFIR challenge always shows 0 solvers

## T-028 Notifications (2026-11-28)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] `notice` table (migration 0048, one row per recipient, index on user, read and creation time) and the single producer `crate::notify::notify(&state, Recipients, NoticeSpec)`; `Recipients` (user, users, scorer, team, event participants, permission holders, except), dedupe by `(user, dedupe_key)` while unread with a `count`, live-only notices with negative ids, links kept on this site, unknown kinds refused
- [x] Text table for every handbook kind in English and French (`notify/texts.rs`), `?lang=` on every read route; player texts never say lab host (unit test)
- [x] Routes: inbox (`unread`, `limit`, `before`, `since`), unread count, read, read all, dismiss, SSE stream with `Last-Event-ID` replay, `/me/banners`, organizer announcements (audited, rate limited); the legacy organizer session gets an empty inbox; maintenance prunes after 30 days
- [x] Producers wired: event state, scoreboard freeze, challenge publish, edit and retire, rules, team join, leave, kick, captain change, role, password, ban and unban, disqualify and reinstate, match result, forfeit, advance and schedule, `rate_limited` on any 429 (live only)
- [ ] Not wired, no hook in the existing code: `team_invited` (no invite flow), `solve_revoked` and `points_changed` (no organizer revoke), scheduled challenge release, `match_starting_soon` (no timer). Flag sharing, instance, VPN and lab host kinds are left to their own producers
- [x] Web: toasts (`ToastProvider`, `useToast`), bell with unread badge, `/notifications` page, banners on player and organizer pages, info mute on Profile, live stream with 30 s polling fallback and the replay guard
- [x] Tests: `tests/notices.rs` (producer dedupe, recipients and team fan out, own notices only, stream resume with `Last-Event-ID`, banners including a ban, announcements, pruning), `notify` unit tests, `web/src/lib/notices.test.ts` (replay guard, mute, queue, SSE parser, grouping)

## T-029 Lab host pool, guard, flag sharing and stop on solve (2026-11-28)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] Guard on the lab host (`kymo-lab::guard`, `capacity`): admission sent with each create, decided under the lab host's lock, hysteresis 5 points, disk floor 1024 MB, settle window at manifest memory, Verifier memory counted. Tests: lab/tests/lab.rs (20 simultaneous starts with room for 5 accept exactly 5; guard stops and resumes below the band; a host without a guard or machine reading starts as before), guard unit tests (8), capacity (4)
- [x] Platform: migration 0047 (lab host settings and health, `event_host_assignment`, event placement settings, challenge tag, shareable and players per instance, `instance_user`, `lab_alert_state`, health samples), `placement.rs` (load balance, fill first, silent move, switch with revoke, tags), shared instances (attach, replica, leave), `lab_health.rs` (samples, history, alerts through `notify`), routes for event lab hosts, assignments, challenge placement, health history, player VPNs and switch. Tests: tests/instances.rs (placement both ways, silent move, switch and revoke, pool locked while running, tag refusal, guard and one alert and history, older host estimated, shared attach, replica and leave, static flag required)
- [x] Web: event Lab hosts and instances panel, Your VPN panel for players, challenge delivery fields, lab host dialog tags and guard settings, Monitor Lab hosts tab (`lib/labHealth.ts`, 4 tests)
- [x] Player notices: `host_full_switch` and `all_hosts_full` on a refused start, `host_switched` and `vpn_profile_revoked` on a switch
- [x] Flag sharing sanctions both sides: strike, notice and `flag_shared` audit for giver and user, team disqualified as a whole, Lift ban and Lift disqualification on the audit page. Test: `sharing_a_flag_sanctions_the_giver_and_the_user` (tests/dynamic_flags.rs); the disqualify test now uses a third player as the giver
- [x] Stop on solve (`event.stop_on_solve`, default on) through the player stop, after the submission. Test: `a_valid_flag_stops_the_players_instance_unless_the_event_keeps_it`
- [x] Checks: cargo fmt, clippy `-D warnings` (workspace, all targets), cargo test --workspace, web tsc, vitest (237), oxlint (no new warning)
- [ ] Not done: `host_assigned` is not sent at join (it would notify every registration); the lab host settings have no test of their own in the web suite; a real multi host run with real VPN gateways has not been tried
- [x] Machines on published ports (no VPN) now list their forwarded ports to the player (`instances::listed`, InstancePanel, MyInstances); a machine on a lab network is still a bare address. Found by running Kymera on a local lab host without a VPN, where the player was given no way in. Test: `a_machine_without_a_vpn_lists_its_forwarded_ports_and_one_on_a_vpn_is_a_bare_address`

## T-030 Tester pass fixes (2026-11-28)
- Status: done
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06
- [x] Server, operations: `GET /health` at the root and never refused by a ban, health reports `database.writable` (write probe plus write errors in the last 120 s) and a failed maintenance run, backups written as `.partial` then renamed, a `<db>.lock` file so restore and a second server refuse a database in use, restore staging file 0600, `help`/`--version` and refusal of an unknown command, a non `sqlite:` URL refused, SIGTERM handled, an interrupted demo seed reseeded
- [x] Server, rules: a solved challenge refuses a new instance, Start after Stop waits for the same cooldown as Restart, a banned session gets 403 "this account is banned", an API token is refused (403) on tokens and webhooks, reserved usernames, display names unique case insensitively, category and event names unique case insensitively, hidden and blank looking characters (U+3164, U+2800, tags and others) refused with their name before the length check, CRLF normalized, Unicode file names kept with an RFC 6266 `filename*`, 422 bodies carry the serde detail
- [x] Server, data: audit records for category, challenge, hint, attachment, settings, event, rules, home reset and CSV export changes; event bundles keep `registration_policy` and drop a stale `freeze_at` and AtTime registration when times are not kept; VM ports named, primary first; the admin instance list shows a shared instance as shared with who is on it
- [x] Server, scores and notices: challenge tiles count only solves before the freeze while the board is frozen (players still see their own solves); `challenge_points_changed`, `participant_added` (not for a draft event) and `participant_removed` notices; `instance_stopped_on_solve` is kept in the inbox; the CSV export taken during a freeze is named `-live`; publishing a dynamic flag challenge whose image manifest does not inject those flags is refused (skipped when the lab host cannot be reached)
- [x] Web: instance panel status region with focus after actions, port name, an `nc` or `ssh -p` line and an Open link for http, Restart and Start disabled with a countdown until `restart_after`, Cancel during a start, a VM boot hint, a refused call reread; the dialog keeps "Correct" in a live region and focus on the result, refreshes the instance when a solve stopped it, and the open challenge is `?challenge=<id>`; modals give focus back to their opener; route changes focus the content and announce the title; radio groups move with arrow keys, Home and End; the account menu takes Home, End and Tab and asks before signing out; contrast tokens darker (win, warning, field line); scoreboard names bounded and the chart axis sized to its labels; registration closed badge and copy for manual registration; My progress lists what is still to solve; Ops says when backups exist but have not run since start; profile and team name limits match the server; editor says Markdown has no images, tables or HTML and the home editor says when HTML was cleaned; audit labels for the new codes
- [x] Checks: cargo fmt, clippy `-D warnings` (workspace, all targets), cargo test --workspace, web `tsc -b`, oxlint (no new warning), vitest (237)
- [x] Not done: the version stays 0.5.1 (same as the tag): bump it at release; `kymo-verifier` has an unused `thiserror` dependency warning (resolved since: released past 0.8, dependency gone)

## T-031 VPN only test stack fixes (2026-11-28)
- Status: todo
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet
- [x] A lab host gateway starts before the first player: `vpn_store::hosts_in_use` also counts the lab hosts of open VPN events (event and challenge pins), and switching an event to the VPN syncs its gateway at once (best effort, logged)
- [x] The lab host creates the gateway's `ccd` directory itself: with no player yet OpenVPN refused to start (`--client-config-dir fails with '/vpn/ccd'`). Test: `the_client_directory_exists_before_any_player_does`
- [x] A tournament created from the events side (`POST /admin/events`, kind `tournament`) gets its tournament row, so `/t/<slug>` no longer says "That could not be found". Test: `a_tournament_made_from_the_events_side_has_a_tournament_page`
- [x] CI e2e green again: the hidden screen reader announcements use `aria-live` instead of a second `role="status"`, the search button is named "Open command palette" again, and the event page says "Registration is not open for this event."
- [x] Every lab host of a VPN event's pool (`event_lab_host`) counts as in use, and changing an event's lab hosts or switching it to the VPN syncs all of them (`vpn::sync_event`), so a load balanced host gets its gateway at once. Test: `every_host_of_a_vpn_events_pool_gets_its_gateway_without_waiting_for_a_player`
- [x] The instance panel shows only the address (ip:port, or ip for a machine) with its copy button and the stop time: no service name, no `nc`/`ssh` command, no Open link, no list of other ports, no VPN sentence
- [x] Lab host failover: a participant of a multi host event whose host is switched off or down is handed over to an eligible host (`placement::failover`, swept every 30 s by the reaper and on lookup). A down host's runs are marked `failed`/`host_lost` (the start is not counted); a switched off host keeps runs going and the handover waits for them to end. The old VPN profile is revoked and the player notified. Test: `players_are_handed_over_when_their_lab_host_is_switched_off_or_goes_down`
- [x] A challenge match's clock starts when either player first opens it, not at the first answer, so both sides count down from the same moment and a match nobody answers still closes. Test: `the_match_clock_starts_when_a_player_opens_it_and_is_the_same_for_both`
- [x] The tournament match page uses the player's own lab host (from `/events/{slug}/lab-hosts`) for the VPN panel and instances in a pooled event, as the event page does, instead of the event's main host: players placed on another host were never asked for that host's profile
- [ ] Every gateway uses tunnel 10.8.0.0/16 and pushes 10.77.0.0/16, so a player cannot hold two of the platform's VPNs at once (e.g. a solo event on one host and a tournament on another). Fix: a tunnel subnet per host and only that host's lab routes
- [x] The Monitor page keeps its tab, open alert, traffic focus and filters, and audit filters in the address (`?tab=bans`, `&q=`, `&size=`), so a refresh or a shared link opens it as it was. e2e: `the monitor keeps its tab and filters across a refresh`
- [x] The Bans list names a banned account (`username` on `GET /admin/monitor/bans`) instead of showing only `user #id`. Test: `banning_a_user_ends_their_sessions_and_staff_cannot_be_banned`
- [x] A restarted lab host takes back its running gateway (`LabVpn::resume` at start, once the platform has written `server.conf`), instead of reporting it as never started until the next sync. Test: `a_restart_resumes_the_gateway_only_once_the_platform_configured_it`
- [x] Web services of a machine (`http`, `https`) get an Open link next to their address
- [x] `tests/judge_docker.rs` runs one test at a time: in parallel the memory hog slowed the fork bomb past its 15 s bound and one test's live container read as another's leftover
- [x] Checks: cargo fmt, clippy `-D warnings` (workspace, all targets), kymo-server `tests/vpn.rs` (31), every kymo-lab test, web build
- [x] Tournament round control: setting "Rounds start" (on their own, or when an organizer or referee starts them), "Round length" (15 min to 3 hours or a custom number of minutes, required for manual rounds) and "Winner" (most points, or first to capture). Manual rounds: players see the round length and wait with no challenges shown; Start round N on the event Settings tab opens every ready match of the round with one countdown; the next round waits until it is started. Migration 0049. Tests: `a_round_started_by_hand_opens_every_match_at_once_and_a_race_ends_at_the_first_capture`, web `duration.test.ts`, e2e `rounds started by hand: players wait with the round length shown, then count down together`
- [x] Switching a running tournament to rounds started by hand keeps the round under way going. Test: `switching_to_rounds_started_by_hand_keeps_the_round_under_way_going`
- [x] Round notices: round started (banner, players), round ready and match needs a decision (organizers), match result for matches that end on their own. Tests in `tests/duel.rs`
- [x] Organizer messages to everyone or one event, banner and lifetime options, read counts, withdraw; organizer page Messages. Tests: `organizers_message_everyone_or_one_event_and_can_withdraw_it`, e2e `an organizer messages every player; the banner stays until the player says got it`
- [x] Notices easier to see: redesigned toasts (bottom right, source and age, countdown bar, sticky for messages and rounds) and banners ("Got it", capped at three), bell that rings and a tab title count, info colour independent of the site accent, no toast over its own banner, no action link to the current page, errors shown inside confirmation dialogs, no focus ring on the page content after navigation
- [x] Tournament instances: a solved challenge stops its run before the answer returns; a finished match stops every run of its challenges. Test: `a_match_stops_solved_instances_and_everything_once_it_is_over`
- [x] First to capture: an answer after the other side solved everything is refused under the answer lock (two simultaneous last flags no longer both count)
- [x] A lab host used only by ended or archived events can be removed; a live one is named in the refusal. Test: `a_lab_host_used_only_by_ended_events_can_be_removed`
- [x] Simulated tournament on a Docker-in-Docker lab host (8 players, real instances, flags read over HTTP, manual rounds, race): 110 of 110 checks
- [x] The platform stops in about a second on SIGTERM with live notice streams open (`shutdown::until_shutdown`), 10 s deadline. Test: `shutdown::tests`; checked live on the test stack
- [x] Review pass: a round starts only while its event is live; a broadcast that cannot be delivered leaves no row; stop on solve and match release share `instances::stop_live`; organizer messages reuse the shared title and body checks; one severity colour map in the web. Permissions probed live: player 403 and anonymous 401 on broadcasts, round start and lab host removal
- [x] Starting a round before any match was opened deadlocked the write lock (found by persona testers). Test: `a_round_started_before_any_match_was_opened_draws_its_challenges_and_returns`
- [x] Persona tester findings fixed: console account for password admins (migration 0051) so they get organizer notices; broadcast counted only once delivered, refused to archived events, 429 with the wait; withdraw closes open toasts and banners (`gone`); static flags with hidden characters or edge spaces refused; blank answers refused before an attempt is used; `Official` checks the tournament in the path before the body; tournament create and start audited and announced; Docker down at start falls back to labs; restore guard; 0600 database files; players told when a running tournament switches to rounds started by hand. Tests: `cargo test -p kymo-server` 286 passed
- [x] Web from the same pass: one answer per double click with a "Checking..." label, wrong flag marked invalid and read out; request timeout with an honest message; offline line; Register on a tournament page before it starts; End and Archive and Make admin asked first; "Upcoming" instead of "Registration open" when registration is closed; match and scoreboard wording and 320 px fit; Messages page counts characters as the server does, keeps a failed send in the dialog, moves focus after send and withdraw; notification focus, wrapping and phone layout; Field descriptions linked to their input; live badge counts jeopardy events and tournaments. Checks: tsc, vitest 240 passed, e2e 62 of 65 in one run (the 3 others pass alone)
- [x] e2e specs no longer assume a fresh database (challenge id, no lab host); the permissions failure was real: a sticky toast covered the Save bar, now toasts stack above any `[data-save-bar]`. Full run: 65 of 65
- [x] Flags compare in Unicode NFC (`kymo-jeopardy`, `unicode-normalization`). Test: `composed_and_decomposed_accents_are_the_same_flag`
- [x] Toasts are drawn inside the open modal dialog, so they are above its backdrop, clickable and read out
- [x] Reinstating a player who is not registered answers 409 "that player is not registered in this event", not the player-facing 403
- [x] Release 0.6.0: version bumped so the release workflow publishes (it skips a version whose tag exists). Checks: clippy `-D warnings` workspace, `cargo test --workspace --locked` 703 passed

- [x] Rounds (manches) in a Jeopardy event: an option with its own countdown, manual start and end, and locking players out of the challenges without removing them (`rounds.rs`, `routes/rounds.rs`, the Rounds tab, `RoundsPanel`).
- [x] Remove an account for good from the users page (`account.rs`, `RemoveUserDialog`).
- [x] WinRM injection for Windows machines, over HTTP or HTTPS, with a password or an NT hash (`winrm.rs`, `ntlm.rs`).
- [x] Container flags written as files by the lab host and checked after start, never as environment variables.

## T-032 Tester pass fixes (2026-12-02)
- Status: todo
- Type: fix
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet

Six persona testers (newcomer, speedrunner, organizer, chaos inputs, operations; the cheater was cut short) on Docker-in-Docker lab hosts.

- [x] Rounds run in order: a round starts only once every earlier round has begun and no later one has, so starting the Final by mistake can no longer end it and retire every challenge. The Rounds tab offers Start on the next round only, asks before starting or ending, and says challenges released before the end are retired (it said nothing closes). Test: `rounds_start_in_order_so_a_misclick_cannot_end_a_later_round`
- [x] A player who registers after a round with a cut is over starts locked after it (`rounds::lock_if_late`). Test: `a_player_who_joins_after_a_cut_is_not_in_the_next_round`
- [x] Admin screens trimmed: explanatory paragraphs became an info icon (`components/InfoTip.tsx`: hover, focus or click, Escape closes, stays on screen, one generic aria label). `Field` and `Num`/`When` take `info`, challenge `Section` help and the Settings sections use it. Done on Rounds, event details, instances and VPN, lab pool, import, Messages, Ops backups, tournament challenges, challenge editor and delivery, SIEM, Rules, Webhooks, monitor detectors and rate rules, lab dialog, Appearance. Kept as visible text: errors, warnings, empty states and confirmation dialogs. tsc, oxlint (no new warnings) and 263 unit tests pass; not browser checked, no e2e run
- [x] Locking late registrants is optional: a checkbox in the Rounds settings (on by default, migration 0056, `lock_late` on PUT and GET of the rounds API; left out on PUT it keeps its value). Test: `a_late_joiner_plays_on_when_the_lock_for_late_players_is_off`. Rust and tsc clean, not browser checked
- [x] Platforms sharing a lab host no longer remove each other's instances: runtime ids are `<tag>-<run>` (`run_tag.rs`, tag in `setting`), the orphan sweep, the ops orphan count, the admin lab instance list and reconcile (`owner_prefix` in the lab API) consider only the platform's own; orphan removals are logged. Tests: `the_reaper_removes_orphans_on_a_lab_host_but_keeps_what_the_platform_owns`, `reconcile_with_an_owner_prefix_spares_another_platforms_instances`, `run_tag::tests`
- [x] The server refuses a static or per-team flag that does not fit the challenge's own prefix and suffix (only the web form did); a hidden character in the prefix or suffix is named. Test: `a_flag_outside_its_own_format_is_refused_so_no_challenge_is_unsolvable`
- [x] Publishing an instance challenge whose image the lab host has no manifest for is refused (manifest mode, host reachable). Test: `a_challenge_whose_image_the_lab_host_does_not_offer_cannot_be_published`
- [x] Launch checklist blocks going from draft straight to live when registration closes with the start; the Overview offers "Reopen until I close it" when registration closed by its policy. Test: `readiness.test.ts`
- [x] Flag sharing defaults to warn then report (`manual`), not a ban; existing events keep their setting. Tests in `tests/dynamic_flags.rs`
- [x] A live run whose lab host failed its last health check is shown with `host_down` and not ready, and the panel says so; an instance that stopped on its own says why and that the start was not counted. Test: `a_player_is_told_when_the_lab_host_of_their_instance_stops_answering`
- [x] A start on a hung lab host fails within 5 s (health preflight) instead of 45 s. Test: `a_start_on_a_lab_host_that_hangs_fails_in_seconds`
- [x] Visitors see a tournament's bracket or standings on its public page, inside the site with a way to sign in, instead of a bare embed and a sign-in wall
- [x] A tournament result identical to the current one is not saved or logged; a result may carry `previous` (the score the official saw) and is refused with 409 when the match changed since; the score dialog sends it. Test: `a_result_reported_twice_is_logged_once_and_a_clash_is_refused`
- [x] CI e2e: at 305 px the Appearance page scrolled sideways on CI's fallback font (the logo file inputs sized to their own text); they now fit the column, and the player header's brand shrinks before the buttons overflow. Check: `the header fits a phone that also shows a scrollbar` with DejaVu Sans forced
- [x] Release 0.7.0
- [ ] Not fixed from the same pass (minor): duplicate display names and Unicode lookalike team names, instance TTL and port not checked against the manifest, `/health` late on a read-only database, no audit line when an instance is found dead, referee may disqualify, README seed-demo text out of date
- [x] Webhook list no longer shows `user:pass@` credentials in the host (2026-12-05). Test: `urls_are_checked_and_only_the_host_is_shown`
- [x] Audit 2026-12-05: clippy -D warnings clean, fmt clean, 765 Rust and 263 web tests pass, dompurify raised to 3.5 (GHSA-qm7q-q8h9-jg8q), gitleaks and semgrep hits are test fixtures or false positives
- [x] Event bundles carry rounds (with lock for late registrants) and lab placement: event settings and each challenge's tag, sharing and users per instance; no hosts, an import uses the single host. `not_shareable` moved to `challenge_store` so import refuses what the placement route refuses (2026-12-06). Test: `a_bundle_carries_rounds_and_lab_placement_but_no_hosts`

## T-033 SIEM (branch monitor, 2026-12-02)
- Status: todo
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: open items below are not done yet

- [x] The monitor is readable by a SIEM: audit, bans, detector alerts and requests (failed by default) as ECS events with stable ids (`siem.rs`). Kymo pushes nothing.
- [x] Event feed `GET /api/v1/siem/events` with a dedicated read only token (Operations > SIEM), cursor pages. Tests: `tests/siem.rs` (token opens only the feed, paging, request filter, revoke)
- [x] JSON lines file `KYMO_SIEM_FILE` for a Wazuh agent or Filebeat, own cursors, rotation, catch up after a failed write. Tests: `tests/siem.rs`
- [x] Organizer console: Operations > SIEM (token, file status, test event, preview of what the SIEM receives)
- [x] `deploy/siem`: Wazuh rules (checked with wazuh-logtest 4.9.2 on real Kymo lines), Elastic index template, Filebeat for the file and for the feed (checked with Filebeat 8.15.3 into Elasticsearch 8.15.3), Kibana dashboard (imported and rendered in Kibana 8.15.3)
- [x] Security updates: curve25519-dalek 5.1.0, react-router 8.5.3 (Dependency advisories workflow green)
- [x] Two flaky e2e tests: a dialog's Close button now matched exactly (a toast's close button is also in the dialog), and the lab host choice is reloaded only after its save answered
- [x] Release 0.8.0
- [ ] An alert's later hits (count, last seen) are not sent again; only its creation is

## T-034 Rounds gate play (2026-12-02)
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: every checklist item below is checked, each with the test or check it names
- Verification: per item below (tests and checks named on each line were run when the item was ticked); grouped into this task when TASKS.md moved to the T-nnn format on 2026-12-06

- [x] With rounds on, challenges were playable before the first round and between rounds (submissions and instance starts went through). Play now waits for a running round (`rounds::between_rounds`, `Play::between_rounds`). Test: `tests/jeopardy.rs` `with_rounds_on_nothing_is_played_while_no_round_runs`; the late-joiner test now starts round 2 before it submits
- [x] The board and the dialog show the wait between rounds (`event.between_rounds`, every challenge `closed`): a banner, flags, hints, files and instances disabled; the rounds panel refetches when a round starts or runs out
- [x] A round whose time ran out stayed `current` until ended by hand: admin showed it running, play stayed open during the rest. `rounds::current` now asks `over_at`. Test: `rounds.rs` `a_round_whose_time_ran_out_is_not_running_any_more`, and the rest case in the jeopardy test
- [x] `lock-below` and locking one participant hung forever (until the client gave up) when a locked player had a running instance: `stop_all_of` took `state.write_lock` the route already held. Locks are written under it, instances stop after it is released. Test: `tests/instances.rs` `locking_a_player_with_a_running_instance_answers_and_stops_it` (fails on a 10 s timeout before the fix)
- [x] Release 0.8.1

## T-035 Event bundles carry rounds and lab placement
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: export writes rounds (with lock_late) and the event and per-challenge lab placement, never host ids; import restores them with the single host, refuses a shareable challenge that cannot be shared, and still takes older bundles
- Verification: `cargo test -p kymo-server --test ops` -> 15 passed, `--test vpn bundle` and `--test dynamic_flags bundle` -> 1 passed each (2026-12-06); worked on branch feat/bundle-rounds-placement, named before the T-nnn format
- [x] Test: `a_bundle_carries_rounds_and_lab_placement_but_no_hosts`

## T-036 Bring docs to the docs contract and format the workspace
- Status: done
- Type: chore
- Branch: chore/T-036-docs-contract
- Depends: -
- Acceptance: `teamflow.py check` reports no errors; `cargo fmt --all --check` is clean
- Verification: `python3 ~/.agents/skills/team-git-workflow/scripts/teamflow.py check` -> 0 error(s) (2026-12-06); `cargo fmt --all --check` -> no output
- [x] TASKS.md sections became T-001 to T-034 with the required fields; MEMORY.md has Current state, Decisions, Pitfalls, Commands
- [x] Example SSH passwords in `docs/DYNAMIC_FLAGS_AND_RESPONDER.md` are placeholders the secret scan no longer flags

## T-037 Settle a lab host's runs when it answers again
- Status: done
- Type: fix
- Branch: fix/T-037-lab-host-resync
- Depends: -
- Acceptance: a run whose instance was lost while its lab host was down ends at the host's first good health check, without the player opening the challenge, so the player can start again
- Verification: `cargo test -p kymo-server --test instances lab_host` -> 15 passed; the new test fails with the hook disabled ("settled at the first good health check") and passes with it (2026-12-06)
- [x] `instances::resync_lab_host`, called from `labs::check_row` on a down to up change; `instance_store::live_on` reads one host's live runs instead of every live run (also used by the orphan pass)
- [x] Test: `a_lab_host_that_answers_again_settles_the_runs_it_lost`

## T-038 Lower database load and share board builds between requests
- Status: done
- Type: perf
- Branch: perf/T-038-db-load
- Depends: -
- Acceptance: no hot query scans a whole table; SQLite runs WAL with synchronous NORMAL and a pool sized to the machine; read-only board views share one build per event until a change is announced
- Verification: `EXPLAIN QUERY PLAN` on the four queries -> SEARCH ... USING INDEX after migration 0057 (was SCAN); `cargo test -p kymo-server --test progress_units` -> 5 passed incl. `readers_share_one_board_until_a_change_is_announced`; `cargo clippy --workspace --all-targets -- -D warnings` clean (2026-12-06)
- [x] Migration 0057: `submission_by_item`, `flag_solve_by_challenge`, `instance_by_event`, `token_expiry`
- [x] `db::connect`: WAL, synchronous NORMAL, busy timeout 5 s, 16 MB cache, temp store in memory, optimize on close, 2 connections per CPU (4 to 16)
- [x] `Board::cached` for scoreboard, timeline, progress and the challenge list, cleared by `AppState::notify`, 2 s at most

## T-039 HTTPS served by Kymo, local certificate authority and local DNS
- Status: done
- Type: feat
- Branch: feat/T-039-https-local-dns
- Depends: -
- Acceptance: with `KYMO_TLS=files` or `local` the server speaks HTTPS (HTTP/2 and 1.1) on `KYMO_ADDR`, keeps client addresses for throttles, reloads or renews its certificate without a restart, offers the local authority at `/ca.crt`, sends HSTS for operator certificates, redirects plain HTTP when asked; `KYMO_DNS_ADDR` answers the event domain and relays other names for private clients only; nothing changes when these are unset
- Verification: `cargo test -p kymo-server --lib tls::` -> 4 passed, `--lib dns::` -> 5 passed (incl. real UDP answer and relay), `--test ops https` -> 1 passed (2026-12-06). Live run of the binary with `KYMO_TLS=local`: curl with the CA -> 200 over HTTP/2 for ctf.lan, scores.ctf.lan and 127.0.0.1; without the CA -> verify error 60; plain port -> 308 to https://ctf.lan:18443/...; /ca.crt -> 200 application/x-x509-ca-cert; 6th wrong login -> 429; openssl shows SAN and the critical name constraint; keys 0600. `KYMO_TLS=files` -> HSTS header, /ca.crt 404, mismatched key refused at start. dig against `KYMO_DNS_ADDR` -> 127.0.0.1 for ctf.lan and board.ctf.lan, NOERROR relay for example.org
- [x] `tls.rs`: configuration, local authority, hot reload, `TlsListener`, redirect router, fingerprint
- [x] `dns.rs`: responder, private-only relay, configuration
- [x] HSTS in `security_headers`, `/ca.crt` route, axum `http2`
- [x] `deploy/kymo.env.example`, `deploy/kymo.service` (`CAP_NET_BIND_SERVICE`), `compose.yaml`, `docs/OPERATIONS.md`
- [x] DNS over TCP (T-041)
- [x] VPN profiles offering the event DNS (split DNS, opt-in) and ACME certificates (T-042)

## T-040 Tell apart people sharing one public address
- Status: done
- Type: fix
- Branch: fix/T-040-shared-address
- Depends: -
- Acceptance: ten people behind one NAT are not throttled or banned together by address-scoped rules or the sign in limit; one noisy browser is throttled alone; a script rotating device ids still meets an address ceiling and ban; moderators see that an address is shared before banning it; callers without a device id keep the old limits
- Verification: `cargo test -p kymo-monitor client` -> 4 passed; `cargo test -p kymo-server --test monitor` -> 14 passed incl. `people_sharing_an_address_are_counted_apart_and_not_banned_together`; `--test api throttle` -> 2 passed (shared address cases); `pnpm exec vitest run` -> 265 passed incl. `src/lib/device.test.ts` (2026-12-06)
- [x] `kymo_monitor::client` (`buckets`, `device_id`, `SHARED_FACTOR`), used by `monitor::gate`
- [x] Sign in limit per browser (5/min) and per address (50/min) with `auth::LoginClient`; success clears only the browser's count (it used to clear the whole address)
- [x] Web sends `x-kymo-device` on every call (`lib/device.ts`, `client.ts` `baseHeaders`, notice stream)
- [x] `request_log.device` (migration 0058), `GET /admin/monitor/addresses/{ip}`, shared address note under the ban form
- [x] Detector alerts on an anonymous address say how many browsers shared it (T-041)
- [x] Per account sign in guard that keeps the owner's browsers in (T-042)

## T-041 Close what T-039 and T-040 left open, clear docs warnings
- Status: done
- Type: fix
- Branch: fix/T-041-leftovers
- Depends: T-039, T-040
- Acceptance: the local DNS answers over TCP (truncated answers can be asked again) and relays over TCP; a detector alert on an anonymous address names how many browsers sent the requests; the docs check has no warnings other than the heading warnings the contract allows for established documents
- Verification: `cargo test -j 2 -p kymo-monitor` -> 25 passed incl. `an_alert_on_an_address_says_when_many_browsers_share_it`; `cargo test -j 2 -p kymo-server --lib dns::` -> 6 passed incl. `answers_over_tcp_and_relays_to_an_upstream_over_tcp`; `--test alerts` -> 6 passed; `cargo clippy -j 2 -p kymo-server -p kymo-monitor --all-targets -- -D warnings` clean; `teamflow.py check` -> 0 errors, 4 warnings (missing headings in ARCHITECTURE, DESIGN, PRD, RULES, kept by choice) (2026-12-06)
- [x] `dns.rs`: TCP listener on the same address, length-prefixed messages, 128 connections, 10 s idle, TCP relay with id check
- [x] `detect.rs`: `Sample.device`, distinct browsers per anonymous subject, "shared address" first evidence line
- [x] MEMORY.md: undated decisions dated from `git blame` of the file before T-036; references resolved to full paths, non-path names written as plain text

## T-042 Per account sign in guard, VPN split DNS, built-in ACME
- Status: done
- Type: feat
- Branch: feat/T-042-account-dns-acme
- Depends: T-039, T-040
- Acceptance: guesses at one account spread over many addresses are stopped after 20 failures in 15 minutes while browsers that signed in to it before still can, and other accounts are unaffected; with KYMO_VPN_DNS the profiles route the DNS address and ask it about the event domain only, and the gateway opens port 53 to it only; KYMO_TLS=acme orders, serves HTTP-01, stores and renews a certificate without a proxy, and starts with a temporary certificate
- Verification: `cargo test -j 2 -p kymo-vpn --lib` -> 27 passed incl. `dns_is_offered_for_the_event_domain_only_and_validated`, `the_dns_server_is_open_on_port_53_only_before_the_drop`; `cargo test -j 2 -p kymo-server --lib -- acme:: tls::` -> 8 passed; `--test api -- throttle account` -> 3 passed incl. `an_account_under_a_spread_out_guessing_attack_stays_open_to_its_owner`; `--test vpn` -> 32 passed; `--test players --test permissions --test monitor` -> 14, 10, 17 passed; `cargo clippy -j 2 -p kymo-server -p kymo-vpn --all-targets -- -D warnings` clean (2026-12-06)
- [x] `state.rs`: `AccountGuard`, `login_blocked(client, account)`, `record_login(client, account, ok)`; organizer password is account ""
- [x] `kymo_vpn::VpnDns`, `server_conf(.., dns)`, `firewall_script(.., dns)`, `KYMO_VPN_DNS`, `KYMO_VPN_DNS_DOMAIN`
- [x] `acme.rs`, `Source::Acme`, challenge route on the plain HTTP router, `KYMO_TLS_ACME_EMAIL`, `KYMO_TLS_ACME_DIRECTORY`
- [ ] Not run: a live order against Let's Encrypt staging (needs a public name and port 80 from the internet); a real OpenVPN 2.6 client resolving through the tunnel

## T-043 Clean docs
- Status: done
- Type: chore
- Branch: chore/T-043-clean-docs
- Depends: -
- Acceptance: no obsolete planning file in docs/; every guide reachable from the README
- Verification: `teamflow.py check` -> 0 errors (2026-12-06)
- [x] Removed `docs/PROMPT.md`: its backlog (tournament challenges, DFIR, participants, Manage Events, Ladder chart) was delivered, see the PROMPT items above; the text stays in git history
- [x] README links `docs/DEMO.md` and mentions HTTPS and local DNS in the operations row

## T-044 Docs follow the contract headings
- Status: done
- Type: chore
- Branch: chore/T-044-doc-headings
- Depends: T-043
- Acceptance: ARCHITECTURE, DESIGN, PRD and RULES carry every heading the docs contract asks for, with real content under each and no section lost
- Verification: `teamflow.py check` -> 0 errors, 0 warnings (2026-12-06)
- [x] Existing sections moved under the contract headings one level down; nothing deleted
- [x] ARCHITECTURE: overview with the current crate layout, interfaces, dependencies, deployment; DESIGN: workflows, states, decisions; PRD: scope, requirements, open questions taken from TASKS; RULES: engineering, security, testing, style, operations

## T-045 Release 0.9.0
- Status: done
- Type: chore
- Branch: chore/T-045-release
- Depends: T-035, T-036, T-037, T-038, T-039, T-040, T-041, T-042, T-043, T-044
- Acceptance: version 0.9.0 in Cargo.toml and Cargo.lock; main pushed so release.yml tests, builds and publishes v0.9.0
- Verification: `cargo update -w --offline` refreshed the lockfile; release run checked with `gh run list` after the push (2026-12-06)
- [x] Version bump and push
- [x] First release run failed in `tsc -b` (`token` lost in `request` by the T-040 `baseHeaders` change); fixed, `tsc -b` clean, vitest 265 passed

## T-046 Green CI and a lighter e2e job
- Status: done
- Type: fix
- Branch: fix/T-046-ci-e2e
- Depends: T-045
- Acceptance: the 5 organizer specs that pick a tournament format pass again; e2e no longer waits for the Rust job nor rebuilds the front end; documentation-only pushes run no CI
- Verification: CI run on the push (2026-12-06), see `gh run list --workflow ci.yml`
- [x] Cause: `getByLabel('Format')` also matched the InfoTip button inside the field label (strict mode, 2 elements); now `getByRole('combobox', { name: /^Format/ })`
- [x] ci.yml: e2e `needs: [web]` only, `web/dist` passed as an artifact, `paths-ignore` for docs and Markdown

## T-047 Help drawer: players report problems, organizers answer and resolve
- Status: doing
- Type: feat
- Branch: feat/T-047-help-tickets
- Depends: T-046
- Acceptance: a signed in player writes to the organizers from a drawer on the right of every page; organizers with `handle_tickets` share one inbox, take a report so nobody answers twice, reply, leave staff only notes, resolve it into history; a player only reaches their own reports; limits and hostile input are refused with a reason
- Verification: `cargo test -p kymo-server --test tickets` (9 tests), vitest (289), Playwright `web/e2e/help.spec.ts` (4 tests)
- [x] Migration 0061 (`ticket`, `ticket_message`), permission `handle_tickets`, `ticket_store.rs`, `routes/tickets.rs`, four notice kinds in English and French
- [x] Web: `components/help` (drawer, player panel, inbox, thread, bulk answer for a group), `api/tickets.ts`, `lib/tickets.ts`
- [x] Organizer console page `/organizer/help` (same inbox, waiting count in the menu, palette entry, `help.spec.ts` third test)
- [x] Referees hold `handle_tickets` by default and forward a report they cannot resolve to the admins (migration 0062, `POST /admin/tickets/{id}/escalate`, Admins view, locked for non admins, notice `ticket_escalated`)
- [x] DFIR questions have an optional answer format shown as the answer box placeholder (migration 0063, `dfir_item.answer_format`, admin form field, `web/e2e/dfir.spec.ts`)
- [ ] Hand a forwarded report back to the referees
- [ ] Picker to hand a ticket to a named colleague, presence, attachments, team chat (see ARCHITECTURE, Help requests)

## T-048 Staff see who solved a challenge
- Status: done
- Type: feat
- Branch: -
- Depends: T-047
- Acceptance: staff with `view_solvers` see who solved a challenge and when; players see it only when the event enables `show_solvers`, from the frozen board
- Verification: `cargo test -p kymo-server --test solvers` (1 test) passed on 2026-12-14
- [x] Permission `view_solvers` (referee, monitor, admin), endpoint `GET /admin/challenges/{id}/solvers`, "Solved by" list in the challenge dialog with names and times.
- [x] Test `tests/solvers.rs` (order, times, DFIR, paging, players refused).
- [x] Event setting `show_solvers` (checkbox in the event's Jeopardy settings) lets players see the same list, from the frozen board.

## T-049 Player Solved by list respects scheduled release
- Status: done
- Type: fix
- Branch: fix/T-049-solvers-release
- Depends: T-048
- Acceptance: `GET /events/{slug}/challenges/{id}/solvers` answers 404 for a challenge whose `release_at` is still ahead, like the challenge list
- Verification: `cargo test -p kymo-server --test solvers` fails without the fix (200 instead of 404) and passes with it; `cargo clippy -p kymo-server --all-targets -D warnings` clean (2026-12-14)
- [x] `GET /events/{slug}/challenges/{id}/solvers` answers 404 for a challenge whose `release_at` is still ahead, like the challenge list does.
- [x] Regression test in `tests/solvers.rs`.

## T-050 Windows machines: memory ceiling in the environment, machines saved as machines
- Status: done
- Type: feat
- Branch: -
- Depends: -
- Acceptance: `KYMO_INSTANCE_MAX_MEMORY_MB` raises the per-instance memory ceiling; a saved machine challenge stays a machine in the form
- Verification: `cargo test -p kymo-server --test instance_caps`; `draft.test.ts` (2026-12-14)
- [x] `KYMO_INSTANCE_MAX_MEMORY_MB` (default 2048, 16 to 262144) sets the platform's ceiling for one instance. It replaces the fixed 2048 in `ResourceCaps` for the docker and labs setups and for the check made when a challenge is saved (`challenge_store::set_instance_caps`, `caps_from_env_value`). Test `tests/instance_caps.rs`.
- [x] The challenge form no longer stops at 2048 (it checks 1 to 262144); the server says when the platform's ceiling is lower.
- [x] A saved challenge did not say it was a machine, so the form showed "Docker" whenever the lab host could not be asked. `instance_config.machine` (optional, stored inside the existing JSON) is written by the form from the manifest's runtime and read back; `fill_kymo.py` sets it for every `Virtual machine` delivery. `draft.test.ts` covers it.
- [x] `fill_kymo.py --max-memory-mb N` (default 2048); a machine made by an earlier run is updated in place (marker and memory) instead of skipped.

## T-051 CI green after the repository was recreated
- Status: done
- Type: fix
- Branch: fix/T-051-ci-green
- Depends: -
- Acceptance: the Dependency advisories and CI workflows pass on main
- Verification: `cargo audit` clean of vulnerabilities; e2e run in GitHub Actions (2026-12-14)
- [x] ecdsa 0.17.1, p521 0.14.1, serde_json 1.0.157 (RUSTSEC-2026-0675, 0662, 0659, 0649, 0650).
- [x] Merged the `monitor` commit left after PR #1 (two flaky e2e tests).
- [x] The header e2e test scrolls the window; `Home`/`End` on a focused tab move between tabs instead.
