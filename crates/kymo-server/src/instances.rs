//! Challenge instance service: the order of checks and side effects around the pure rules in
//! kymo-instances and the container runtime. A start reserves its row under the write lock,
//! releases the lock, and only then talks to the container platform, so a slow image pull
//! never blocks bracket writes.

use kymo_core::EventState;
use kymo_instances::{
    Action, Denied, InstanceSpec, InstanceState, Placement, Policy, RuntimeStatus, StartExtras,
    StartRequest, Usage, authorize, effective_state, expires_at,
};
use serde_json::{Value, json};

use crate::challenge_store::{self, ChallengeRow};
use crate::error::ApiError;
use crate::event_store::{self, EventRow};
use crate::instance_store::{self as store, InstanceRow, NewRun, Owner};
use crate::jeopardy_store::Scorer;
use crate::labs;
use crate::placement;
use crate::run_flags;
use crate::state::{AppState, InstanceSetup};
use crate::submit::{Play, open_for_play};
use crate::verify_store;
use crate::vpn;

/// This challenge's start budget: its own override if an organizer set one, else the event's
/// own default. The same either way for a Jeopardy event or a tournament. Restart cooldown and
/// concurrency stay the same for every challenge.
fn max_starts(challenge: &ChallengeRow, event: &EventRow) -> u32 {
    challenge
        .max_starts_override()
        .unwrap_or_else(|| u32::try_from(event.max_starts).unwrap_or(5))
}

fn setup(state: &AppState) -> Result<&InstanceSetup, ApiError> {
    state
        .instance_setup()
        .ok_or_else(|| ApiError::Unavailable("instances are not enabled on this server".into()))
}

fn denied(reason: Denied) -> ApiError {
    ApiError::Conflict(reason.to_string())
}

/// Why a challenge's instances stay one per participant, or none when the event shares them.
/// These limits hold whatever the organizer chose for the event: a Responder is fixed by each
/// player, a flag made for one participant cannot sit on a box everyone reads, and a tournament
/// match compares two sides on boxes of their own. A challenge is shared only when its organizer
/// marked it shareable, since one that keeps state or gives a root shell must not be by default.
pub fn dedicated_because(event: &EventRow, challenge: &ChallengeRow) -> Option<&'static str> {
    if event.instance_mode != "shared" {
        Some("the event gives every participant their own instance")
    } else if event.kind != "jeopardy" {
        Some("a tournament match gives each side a machine of its own")
    } else if challenge.responder {
        Some("every participant fixes their own Responder machine")
    } else if !challenge.shareable {
        Some("the challenge is not marked shareable")
    } else if challenge.flag_mode == "dynamic"
        || challenge.uses_flag_set()
        || matches!(challenge.flag, kymo_jeopardy::FlagSpec::PerTeam { .. })
    {
        Some("shared instances need a static flag")
    } else {
        None
    }
}

const SWITCH_VPN: &str = "Your current VPN is full. Switch to another VPN to start this challenge.";
const ALL_FULL: &str = "All VPNs are full right now. Try again in a few minutes.";
const NOT_NOW: &str = "This challenge can't start right now. Try again in a few minutes.";

/// The words a player gets when their host is full: switch if another VPN of the event has
/// room, else wait. Every VPN full is also worth an organizer's attention.
async fn full_notice(state: &AppState, event: &EventRow, scorer: Scorer, host: i64) -> ApiError {
    use crate::notify::{NoticeSpec, Recipients, Severity};
    // A host with nothing running is not full of players: this one instance did not fit, or the
    // host is not ready. Say so, not that the VPN is full.
    let idle = crate::lab_store::get(&state.pool, host)
        .await
        .is_ok_and(|row| row.running == Some(0));
    if idle {
        return ApiError::Unavailable(NOT_NOW.into());
    }
    let tell = |kind: &'static str| {
        NoticeSpec::new(kind, Severity::Warning)
            .event(event.id)
            .dedupe(format!(
                "{kind}:{}:{}:{}",
                event.id,
                scorer.kind(),
                scorer.id()
            ))
            .link(crate::notify::event_link(&event.kind, &event.slug))
    };
    if event.pooled()
        && let Ok(hosts) = placement::pool(state, event).await
    {
        if hosts.iter().any(|h| h.id != host && h.eligible) {
            crate::notify::notify(state, Recipients::Scorer(scorer), tell("host_full_switch"))
                .await;
            return ApiError::Unavailable(SWITCH_VPN.into());
        }
        crate::labs::all_hosts_full(state, event).await;
    }
    crate::notify::notify(state, Recipients::Scorer(scorer), tell("all_hosts_full")).await;
    ApiError::Unavailable(ALL_FULL.into())
}

/// Refuses a start early when the host said at its last check that it is at its guard. The
/// lab host decides for good with its live numbers; this only saves a call that would fail.
async fn precheck(
    state: &AppState,
    event: &EventRow,
    scorer: Scorer,
    host: Option<i64>,
) -> Result<(), ApiError> {
    let Some(id) = host else {
        return Ok(());
    };
    let row = crate::lab_store::get(&state.pool, id).await?;
    if row.guard_active {
        return Err(full_notice(state, event, scorer, id).await);
    }
    Ok(())
}

/// Attaches the participant to a live shared instance of the challenge on their host: the one
/// they already use, else the oldest with room. None when there is none to join and a new one
/// (the first, or a replica once every one is full) must start. Joining gives the instance a
/// full lifetime from now.
async fn attach(
    state: &AppState,
    play: &Play,
    challenge: &ChallengeRow,
    lab_host_id: Option<i64>,
    ttl_secs: i64,
) -> Result<Option<InstanceRow>, ApiError> {
    let now = state.now();
    let _guard = state.write_lock.lock().await;
    if let Some(row) = store::joined_shared(&state.pool, challenge.id, play.scorer).await? {
        return Ok(Some(row));
    }
    let live = store::live_shared(&state.pool, play.event.id, challenge.id, lab_host_id).await?;
    let room = live.into_iter().find(|(row, users)| {
        row.expires_at > now
            && challenge
                .max_users_per_instance
                .is_none_or(|max| *users < max)
    });
    let Some((row, _)) = room else {
        return Ok(None);
    };
    store::join(&state.pool, row.id, play.scorer, now).await?;
    store::extend(&state.pool, row.id, expires_at(now, ttl_secs)).await?;
    Ok(Some(store::by_id(&state.pool, row.id).await?))
}

/// The participant leaves a shared instance; the last one to leave removes it.
async fn leave(
    state: &AppState,
    setup: &InstanceSetup,
    row: &InstanceRow,
    scorer: Scorer,
) -> Result<InstanceRow, ApiError> {
    let _guard = state.write_lock.lock().await;
    if store::leave(&state.pool, row.id, scorer).await? == 0 {
        end_run(state, setup, row, InstanceState::Stopped).await?;
    }
    store::by_id(&state.pool, row.id).await
}

/// The container a challenge asks for, checked against the platform ceilings.
pub fn spec_of(challenge: &ChallengeRow, setup: &InstanceSetup) -> Result<InstanceSpec, ApiError> {
    if !challenge.requires_instance {
        return Err(ApiError::NotFound);
    }
    let config = challenge
        .instance_config
        .as_deref()
        .ok_or_else(|| ApiError::Unavailable("this challenge has no instance configured".into()))?;
    let spec: InstanceSpec = serde_json::from_str(config).map_err(|_| ApiError::Internal)?;
    spec.validate(&setup.caps)
        .map_err(|_| ApiError::Unavailable("this challenge has no valid instance setup".into()))?;
    Ok(spec)
}

/// The endpoints the lab host reported for a run, as they were stored.
fn endpoints(stored: Option<&str>) -> Value {
    stored
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .filter(Value::is_array)
        .unwrap_or_else(|| json!([]))
}

/// The other published services of a machine, by name, for the player to connect to.
/// The other published services. A lab host also lists the primary port under its name; that
/// one is the address itself, so it is named by `port_name` and left out here.
fn services(extra: Option<&str>, primary: Option<i64>) -> Value {
    json!(
        store::extra_services(extra)
            .into_iter()
            .filter(|p| Some(i64::from(p.host)) != primary)
            .map(|p| json!({ "name": p.name, "port": p.host }))
            .collect::<Vec<_>>()
    )
}

/// What the address is (ssh, http), when the lab host named it.
fn port_name(extra: Option<&str>, primary: Option<i64>) -> Option<String> {
    let primary = primary?;
    store::extra_services(extra)
        .into_iter()
        .find(|p| i64::from(p.host) == primary)
        .map(|p| p.name)
}

/// Whether the player is given the run's ports: always for a container, and for a machine only
/// when it is not on a lab network (then its forwarded ports are the only way in).
fn listed(machine: bool, lab_ip: Option<&str>) -> bool {
    !machine || lab_ip.is_none()
}

/// What a player sees. The container handle and environment are never included.
pub fn view(
    setup: &InstanceSetup,
    row: &InstanceRow,
    starts_used: u32,
    starts_max: u32,
    now: i64,
) -> Value {
    let state = row
        .record()
        .map(|r| effective_state(&r, now))
        .unwrap_or(InstanceState::Failed);
    // The address is shown only once the service answers, never before and never after.
    let connect = state == InstanceState::Running && row.host_port.is_some();
    // A lab instance is reached at its private address through the player's VPN.
    let host = row
        .lab_ip
        .clone()
        .or_else(|| row.public_host.clone())
        .unwrap_or_else(|| setup.public_host.clone());
    json!({
        "id": row.id,
        "state": state.as_str(),
        "ready": state == InstanceState::Running,
        "failure": row.failure,
        "network": if row.lab_ip.is_some() { "vpn" } else { "published" },
        "host": connect.then_some(host),
        // A machine on the player's VPN network is given as an address alone: every port is open
        // on it, so the player scans it. Without a VPN only its forwarded ports reach it, so those
        // are listed like a container's.
        "machine": row.machine,
        "port": (connect && listed(row.machine, row.lab_ip.as_deref())).then_some(row.host_port).flatten(),
        "services": if connect && listed(row.machine, row.lab_ip.as_deref()) { services(row.extra_ports.as_deref(), row.host_port) } else { json!([]) },
        "port_name": if connect && listed(row.machine, row.lab_ip.as_deref()) { port_name(row.extra_ports.as_deref(), row.host_port) } else { None },
        // Where the machine and, for a Responder, its Verifier can be reached.
        "endpoints": if connect { endpoints(row.endpoints.as_deref()) } else { json!([]) },
        // Every participant uses this one: no stop or restart, starting again gives it more time.
        "shared": row.is_shared(),
        "started_at": row.started_at,
        "expires_at": row.expires_at,
        "remaining_secs": if state.is_live() { (row.expires_at - now).max(0) } else { 0 },
        "starts_used": starts_used,
        "starts_max": starts_max,
        // A restart, or a new start after a stop, is refused before this time.
        "restart_after": row.started_at.saturating_add(setup.policy.restart_cooldown_secs),
    })
}

/// A live run whose lab host failed its last health check (every 30 seconds) may not answer:
/// the player is told so, rather than shown a machine that is ready. The run itself is settled
/// once the host answers again.
async fn with_host_state(state: &AppState, row: &InstanceRow, mut shown: Value) -> Value {
    let down = match row.lab_host_id {
        Some(id) if shown["state"] == "running" || shown["state"] == "starting" => {
            crate::lab_store::get(&state.pool, id)
                .await
                .is_ok_and(|lab| lab.last_error.is_some())
        }
        _ => false,
    };
    if down {
        shown["ready"] = json!(false);
    }
    shown["host_down"] = json!(down);
    shown
}

pub async fn current(
    state: &AppState,
    play: &Play,
    challenge: &ChallengeRow,
) -> Result<Value, ApiError> {
    let setup = setup(state)?;
    spec_of(challenge, setup)?;
    let max_starts = max_starts(challenge, &play.event);
    if let Some(row) = store::joined_shared(&state.pool, challenge.id, play.scorer).await? {
        let row = refresh(state, setup, row).await?;
        let used = store::starts_used(&state.pool, challenge.id, play.scorer).await?;
        let shown = view(setup, &row, used, max_starts, state.now());
        return Ok(with_host_state(state, &row, shown).await);
    }
    match store::latest(&state.pool, challenge.id, play.scorer).await? {
        Some(row) => {
            // Settle the run first, so the start budget below already reflects a failure.
            let row = refresh(state, setup, row).await?;
            let used = store::starts_used(&state.pool, challenge.id, play.scorer).await?;
            let shown = view(setup, &row, used, max_starts, state.now());
            Ok(with_host_state(state, &row, shown).await)
        }
        None => Ok(json!({
            "state": "none",
            // Whether starting joins the event's shared instance instead of starting one's own.
            "may_share": dedicated_because(&play.event, challenge).is_none(),
            "starts_used": store::starts_used(&state.pool, challenge.id, play.scorer).await?,
            "starts_max": max_starts,
        })),
    }
}

/// How long a started container may take to answer before the start counts as failed. Two minutes: a crowd
/// starting at once makes the lab host slow, and a start that fails only because it was late wastes a try.
pub const READY_TIMEOUT_SECS: i64 = 120;

/// Whether the service of a started instance accepts connections: through the gateway for a
/// private lab, straight to the published port otherwise.
async fn probe(state: &AppState, setup: &InstanceSetup, row: &InstanceRow) -> bool {
    match (
        &row.lab_ip,
        row.host_port.and_then(|p| u16::try_from(p).ok()),
    ) {
        (Some(ip), Some(port)) => {
            // A lab host may still be setting the instance up (writing its flags): not ready.
            if let (Some(handle), Ok(target)) = (
                row.handle.as_deref(),
                labs::target(state, setup, row.lab_host_id).await,
            ) && !target.runtime.ready(handle).await
            {
                return false;
            }
            vpn::lab_reachable(state, row.lab_host_id.unwrap_or(0), ip, port).await
        }
        // The runtime the run lives on checks its own way: a remote lab host is reached the way
        // a player will reach it, from this server to its public address.
        (None, Some(port)) => match labs::target(state, setup, row.lab_host_id).await {
            Ok(target) => target.runtime.reachable(port).await,
            Err(_) => false,
        },
        _ => false,
    }
}

/// Copies a Responder run's Verifier log into the platform's database, so organizers can still
/// read it after the instance and its Verifier are gone. Only a run that has a Verifier is asked;
/// the copy is best effort and never blocks or fails what called it, and calling it again only
/// adds the runs not copied yet.
async fn archive_verify_log(state: &AppState, row: &InstanceRow) {
    archive_verify_log_from(state, row, false).await;
}

/// `healthy_only` skips a lab host whose last health check failed: the periodic copy made by the
/// reaper would otherwise wait for a connect timeout on every Responder run of a dead host, every
/// pass. The copy made when a run ends still tries whatever the last check said.
async fn archive_verify_log_from(state: &AppState, row: &InstanceRow, healthy_only: bool) {
    let (Some(_), Some(host), Some(handle)) = (
        row.verifier_ip.as_ref(),
        row.lab_host_id,
        row.handle.as_deref(),
    ) else {
        return;
    };
    let copied = async {
        let lab = crate::lab_store::get(&state.pool, host).await?;
        if healthy_only && lab.last_error.is_some() {
            return Ok(0);
        }
        let client = state.labs().client(&lab)?;
        let log = client
            .verify_log(handle)
            .await
            .map_err(|_| ApiError::Unavailable("the Verifier does not answer".into()))?;
        verify_store::archive(&state.pool, row.id, &log).await
    }
    .await;
    if let Err(e) = copied {
        tracing::warn!("copying the Verifier log of instance {}: {e:?}", row.id);
    }
}

/// The Verifier runs of one instance, for an organizer. A live instance is copied first so the
/// list is current; an ended one is read from the platform's own copy, which is why it still
/// works after the instance expired. A run with no Verifier has no log.
pub async fn verify_log(state: &AppState, id: i64) -> Result<Value, ApiError> {
    let row = store::by_id(&state.pool, id).await?;
    if row.state == "starting" || row.state == "running" {
        archive_verify_log(state, &row).await;
    }
    let runs = verify_store::list(&state.pool, id).await?;
    if runs.is_empty() && row.verifier_ip.is_none() {
        return Err(ApiError::NotFound);
    }
    Ok(Value::Array(runs))
}

/// Brings a live run's stored state in line with reality: a `starting` run becomes `running`
/// when its service answers and fails when it never does; a run whose container exited or
/// vanished fails. Safe to call from anywhere, any number of times.
async fn refresh(
    state: &AppState,
    setup: &InstanceSetup,
    row: InstanceRow,
) -> Result<InstanceRow, ApiError> {
    if row.state != "starting" && row.state != "running" {
        return Ok(row);
    }
    let now = state.now();
    if now >= row.expires_at {
        return Ok(row);
    }
    // A virtual machine says how long it needs to boot; a container gets the usual minute.
    let ready_limit = row
        .ready_secs
        .unwrap_or(READY_TIMEOUT_SECS)
        .max(READY_TIMEOUT_SECS);
    let Some(handle) = row.handle.clone() else {
        // The container is still being created. A start stuck here for too long is dropped.
        if now - row.started_at > READY_TIMEOUT_SECS {
            store::mark_failed(&state.pool, row.id, now, "never_ready").await?;
            return store::by_id(&state.pool, row.id).await;
        }
        return Ok(row);
    };
    // A runtime that cannot be asked right now says nothing about the container.
    let Ok(target) = labs::target(state, setup, row.lab_host_id).await else {
        return Ok(row);
    };
    if let Ok(RuntimeStatus::Exited | RuntimeStatus::Missing) = target.runtime.status(&handle).await
    {
        archive_verify_log(state, &row).await;
        let _ = target.runtime.stop(&handle).await;
        store::mark_failed(&state.pool, row.id, now, "exited").await?;
        return store::by_id(&state.pool, row.id).await;
    }
    if row.state == "starting" {
        if probe(state, setup, &row).await {
            store::mark_ready(&state.pool, row.id).await?;
        } else if now - row.started_at > ready_limit {
            let _ = target.runtime.stop(&handle).await;
            store::mark_failed(&state.pool, row.id, now, "never_ready").await?;
        }
        return store::by_id(&state.pool, row.id).await;
    }
    Ok(row)
}

/// Gives a freshly started container a few seconds to answer, so a quick service is reported
/// running in the same response. A slow one stays `starting` and the page polls.
async fn wait_ready(state: &AppState, setup: &InstanceSetup, id: i64) -> Result<(), ApiError> {
    for _ in 0..10 {
        let row = store::by_id(&state.pool, id).await?;
        if row.state != "starting" {
            return Ok(());
        }
        if probe(state, setup, &row).await {
            return store::mark_ready(&state.pool, id).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    Ok(())
}

/// Ends a run: the container first, then the row. If the platform refuses, the row stays
/// live so the reaper retries.
/// Ends a run. The run is over on the platform whatever the lab host says: a host that cannot be
/// reached (a network cut, a reboot) must not keep a player's run "live" and block their next
/// start. When the host could not be asked, the container may still exist; the host removes it
/// when its time is up, and the platform's orphan pass and "reconcile" remove it too.
/// Returns whether the host confirmed the stop (false: left for the host to clean up).
async fn end_run(
    state: &AppState,
    setup: &InstanceSetup,
    row: &InstanceRow,
    outcome: InstanceState,
) -> Result<bool, ApiError> {
    // The Verifier goes with the instance: keep its log first.
    archive_verify_log(state, row).await;
    let mut confirmed = true;
    if let Some(handle) = &row.handle {
        let stopped = match labs::target(state, setup, row.lab_host_id).await {
            Ok(target) => target.runtime.stop(handle).await.map_err(|e| e.to_string()),
            Err(e) => Err(format!("{e:?}")),
        };
        if let Err(why) = stopped {
            tracing::warn!(
                "instance {} ended on the platform but could not be stopped on its host ({why}); the host removes it when its time is up",
                row.id
            );
            confirmed = false;
        }
    }
    store::mark_ended(&state.pool, row.id, outcome, state.now()).await?;
    // A run that timed out, or that the host was not asked about, leaves a trace in the audit
    // trail (and so in the SIEM): players stopping their own runs are audited where they ask.
    if outcome == InstanceState::Expired || !confirmed {
        let action = if outcome == InstanceState::Expired {
            "instance_expired"
        } else {
            "instance_stop_unconfirmed"
        };
        let _ = crate::monitor_store::audit(
            &state.pool,
            state.now(),
            None,
            action,
            "instance",
            row.id,
            &format!("challenge={} host_confirmed={confirmed}", row.challenge_id),
        )
        .await;
    }
    Ok(confirmed)
}

pub async fn start(
    state: &AppState,
    play: &Play,
    challenge: &ChallengeRow,
    user_id: i64,
) -> Result<Value, ApiError> {
    begin(state, play, challenge, user_id, Action::Start).await
}

pub async fn restart(
    state: &AppState,
    play: &Play,
    challenge: &ChallengeRow,
    user_id: i64,
) -> Result<Value, ApiError> {
    begin(state, play, challenge, user_id, Action::Restart).await
}

async fn begin(
    state: &AppState,
    play: &Play,
    challenge: &ChallengeRow,
    user_id: i64,
    action: Action,
) -> Result<Value, ApiError> {
    let setup = setup(state)?;
    let spec = spec_of(challenge, setup)?;
    let now = state.now();
    open_for_play(state, play, challenge, now).await?;
    let scorer = play.scorer;
    // A solved challenge has nothing left to find, and the page says so: the server agrees
    // instead of handing out a container that only takes a start and a slot.
    if crate::jeopardy_store::is_solved(&state.pool, challenge.id, scorer.id()).await? {
        return Err(ApiError::Conflict(
            "you solved this challenge, so a new instance cannot be started for it".into(),
        ));
    }
    let max_starts = max_starts(challenge, &play.event);
    let policy = Policy {
        max_starts,
        ..setup.policy
    };

    // Where this run will live: the challenge's own lab host, else the event's (or the
    // participant's host of the event's pool), else this machine's runtime.
    let lab_host_id = placement::host_for(state, &play.event, scorer, challenge).await?;
    if let Some(id) = lab_host_id {
        labs::usable(state, id).await?;
    }
    if lab_host_id.is_none() && !setup.runtime.can_start() {
        return Err(ApiError::Unavailable(
            "this server runs no challenge containers itself: an organizer must choose a lab host for this event or challenge".into(),
        ));
    }
    let target = labs::target(state, setup, lab_host_id).await?;

    // Flags this run needs (dynamic flags, or the one a Verifier will release). Only a lab host
    // can hand them out, and a Responder needs the private network for its Verifier.
    let flags = run_flags::plan(&state.pool, challenge).await?;
    let shared = flags.is_empty() && dedicated_because(&play.event, challenge).is_none();
    let owner = if shared {
        Owner::Shared {
            event_id: play.event.id,
        }
    } else {
        Owner::Participant(scorer)
    };
    if shared && action == Action::Restart {
        return Err(ApiError::Conflict(
            "other players use this instance, so only an organizer can restart it".into(),
        ));
    }
    if shared && let Some(row) = attach(state, play, challenge, lab_host_id, spec.ttl_secs).await? {
        placement::mark_used(state, play.event.id, scorer).await?;
        let row = refresh(state, setup, row).await?;
        let used = store::starts_used(&state.pool, challenge.id, scorer).await?;
        return Ok(view(setup, &row, used, max_starts, state.now()));
    }
    // A new instance on the host: refused early when the host is known to be at its guard.
    precheck(state, &play.event, play.scorer, lab_host_id).await?;
    // The platform builds the name, and records it before asking anyone to start anything.
    let name = format!(
        "kymo-c{}-{}{}-{}",
        challenge.id,
        &owner.kind()[..1],
        owner.id(),
        kymo_lab::naming::random_suffix()
    );

    // VPN mode: the private network exists and the gateway is on it before we start. A shared
    // instance has one network per host that every player of the event may reach.
    let vpn_lab = if play.event.network_mode == "vpn" {
        if state.vpn_setup().is_none() {
            return Err(ApiError::Unavailable(
                "this event needs the VPN, which is not enabled on this server".into(),
            ));
        }
        Some(vpn::lab_for(state, play.event.id, owner, lab_host_id.unwrap_or(0)).await?)
    } else {
        None
    };

    if (!flags.is_empty() || challenge.responder) && lab_host_id.is_none() {
        return Err(ApiError::Unavailable(
            "this challenge needs a lab host: an organizer must choose one for the event".into(),
        ));
    }
    if (!flags.is_empty() || challenge.responder)
        && let Some(id) = lab_host_id
    {
        labs::require_flag_support(state, id).await?;
    }
    if challenge.responder && vpn_lab.is_none() {
        return Err(ApiError::Unavailable(
            "this challenge needs the private VPN network".into(),
        ));
    }
    let claimed = 'claim: {
        let mut _guard = state.write_lock.lock().await;
        let latest = if shared {
            // Another player started one while this one waited for the lock: join theirs.
            drop(_guard);
            if let Some(row) = attach(state, play, challenge, lab_host_id, spec.ttl_secs).await? {
                placement::mark_used(state, play.event.id, scorer).await?;
                let row = refresh(state, setup, row).await?;
                let used = store::starts_used(&state.pool, challenge.id, scorer).await?;
                return Ok(view(setup, &row, used, max_starts, state.now()));
            }
            _guard = state.write_lock.lock().await;
            None
        } else {
            let latest = store::latest(&state.pool, challenge.id, scorer).await?;
            let record = latest.as_ref().map(InstanceRow::record).transpose()?;
            // A second click on Start (or a second tab) while the first run is still going is not
            // an error and not a new start: the player gets the run they already have.
            if action == Action::Start
                && let (Some(row), Some(rec)) = (&latest, &record)
                && effective_state(rec, now).is_live()
            {
                break 'claim Err(row.clone());
            }
            let usage = Usage {
                starts_used: store::starts_used(&state.pool, challenge.id, scorer).await?,
                live_elsewhere: store::live_elsewhere(
                    &state.pool,
                    play.event.id,
                    challenge.id,
                    scorer,
                    now,
                )
                .await?,
            };
            authorize(&policy, record.as_ref(), usage, action, now).map_err(denied)?;
            latest
        };
        let (lab_ip, verifier_ip) = match &vpn_lab {
            // A Responder takes two addresses: the machine and its Verifier.
            Some(lab) if challenge.responder => {
                let mut ips = vpn::free_lab_ips(state, lab, 2).await?.into_iter();
                (ips.next(), ips.next())
            }
            Some(lab) => (Some(vpn::free_lab_ip(state, lab).await?), None),
            None => (None, None),
        };
        let run_id = store::insert(
            &state.pool,
            &NewRun {
                event_id: play.event.id,
                challenge_id: challenge.id,
                owner,
                user_id,
                started_at: now,
                expires_at: expires_at(now, spec.ttl_secs),
                state: "starting",
                lab_ip: lab_ip.as_deref(),
                lab_host_id,
                name: &name,
                public_host: &target.host,
                verifier_ip: verifier_ip.as_deref(),
            },
        )
        .await?;
        run_flags::keep(&state.pool, run_id, &flags).await?;
        if shared {
            store::join(&state.pool, run_id, scorer, now).await?;
        }
        let previous = latest.filter(|r| r.state == "running" || r.state == "starting");
        Ok((run_id, previous, lab_ip, verifier_ip))
    };
    let (run_id, previous, lab_ip, verifier_ip) = match claimed {
        Ok(claim) => claim,
        Err(row) => {
            let row = refresh(state, setup, row).await?;
            let used = store::starts_used(&state.pool, challenge.id, scorer).await?;
            let mut shown = view(setup, &row, used, max_starts, state.now());
            shown["resumed"] = json!(true);
            return Ok(shown);
        }
    };

    if let Some(old) = previous {
        let outcome = old
            .record()
            .map(|r| effective_state(&r, now))
            .ok()
            .filter(|s| *s == InstanceState::Expired)
            .unwrap_or(InstanceState::Stopped);
        if let Err(e) = end_run(state, setup, &old, outcome).await {
            store::mark_failed(&state.pool, run_id, state.now(), "start_failed").await?;
            return Err(e);
        }
    }

    let placement = match (&vpn_lab, &lab_ip) {
        (Some(lab), Some(ip)) => Placement::Lab {
            network: lab.network.clone(),
            ip: ip.clone(),
            // The network's own address: where a virtual machine's ports are forwarded.
            gateway: state
                .vpn_setup()
                .and_then(|s| vpn::lab_subnet(s, lab).ok())
                .and_then(|n| n.host(1))
                .map(|a| a.to_string()),
            // So the machine can start a connection to its player.
            route: state.vpn_setup().and_then(|s| vpn::lab_route(s, lab)),
        },
        _ => Placement::Published,
    };
    if vpn_lab.is_some() {
        // Let the player's tunnel reach the lab before the container is up.
        if let Err(e) = vpn::sync_host(state, lab_host_id.unwrap_or(0)).await {
            store::mark_failed(&state.pool, run_id, state.now(), "start_failed").await?;
            return Err(e);
        }
    }
    let tag = crate::run_tag::tag(&state.pool).await?;
    let request = StartRequest {
        files: Vec::new(),
        instance_id: crate::run_tag::runtime_id(&tag, run_id),
        spec,
        placement,
        name: Some(name.clone()),
        meta: vec![
            ("event".into(), play.event.id.to_string()),
            ("challenge".into(), challenge.id.to_string()),
            ("owner".into(), format!("{}:{}", scorer.kind(), scorer.id())),
            ("user".into(), user_id.to_string()),
        ],
    };
    let extras = StartExtras {
        flags: flags.iter().map(|f| f.flag.clone()).collect(),
        verifier_ip: verifier_ip.clone(),
    };
    match target.runtime.start_with(&request, &extras).await {
        Ok(outcome) => {
            store::mark_started(&state.pool, run_id, &outcome.started).await?;
            store::set_endpoints(&state.pool, run_id, &outcome.endpoints).await?;
            wait_ready(state, setup, run_id).await?;
        }
        Err(e) => {
            tracing::warn!("starting instance {run_id}: {e}");
            store::mark_failed(&state.pool, run_id, state.now(), "start_failed").await?;
            // The player gets a short line below; the organizers get the lab host's own words.
            if let Some(host) = lab_host_id
                && let Ok(row) = crate::lab_store::get(&state.pool, host).await
            {
                crate::notify::hooks::lab_host_refused(
                    state,
                    &play.event,
                    &row,
                    &challenge.title,
                    &e.to_string(),
                )
                .await;
            }
            if let Some(host) = lab_host_id
                && e.to_string().contains("the lab host is full")
            {
                // The lab host's guard refused it: its numbers are newer than ours.
                let _ = crate::labs::refresh_one(state, host).await;
                return Err(full_notice(state, &play.event, play.scorer, host).await);
            }
            return Err(ApiError::Unavailable(
                "could not start the instance, try again later".into(),
            ));
        }
    }
    placement::mark_used(state, play.event.id, scorer).await?;
    let row = store::by_id(&state.pool, run_id).await?;
    let used = store::starts_used(&state.pool, challenge.id, scorer).await?;
    Ok(view(setup, &row, used, max_starts, state.now()))
}

pub async fn stop(
    state: &AppState,
    play: &Play,
    challenge: &ChallengeRow,
) -> Result<Value, ApiError> {
    let setup = setup(state)?;
    spec_of(challenge, setup)?;
    let now = state.now();
    // Stopping spends no start budget, so the policy's own max_starts is never checked here;
    // the resolved value is only needed to report starts_max back to the player below.
    let max_starts = max_starts(challenge, &play.event);
    if let Some(row) = store::joined_shared(&state.pool, challenge.id, play.scorer).await? {
        let ended = leave(state, setup, &row, play.scorer).await?;
        let used = store::starts_used(&state.pool, challenge.id, play.scorer).await?;
        return Ok(view(setup, &ended, used, max_starts, now));
    }
    let _guard = state.write_lock.lock().await;
    let latest = store::latest(&state.pool, challenge.id, play.scorer).await?;
    let record = latest.as_ref().map(InstanceRow::record).transpose()?;
    authorize(
        &setup.policy,
        record.as_ref(),
        Usage::default(),
        Action::Stop,
        now,
    )
    .map_err(denied)?;
    let row = latest.ok_or(ApiError::NotFound)?;
    end_run(state, setup, &row, InstanceState::Stopped).await?;
    let ended = store::by_id(&state.pool, row.id).await?;
    let used = store::starts_used(&state.pool, challenge.id, play.scorer).await?;
    Ok(view(setup, &ended, used, max_starts, now))
}

/// Stops this participant's run of a challenge if one is live; whether something was stopped.
/// Failures are logged, never returned: the caller has already done what mattered.
pub async fn stop_live(state: &AppState, play: &Play, challenge: &ChallengeRow) -> bool {
    let live = match store::joined_shared(&state.pool, challenge.id, play.scorer).await {
        Ok(Some(_)) => true,
        Ok(None) => store::latest(&state.pool, challenge.id, play.scorer)
            .await
            .ok()
            .flatten()
            .is_some_and(|r| r.state == "running" || r.state == "starting"),
        Err(_) => false,
    };
    if !live {
        return false;
    }
    match stop(state, play, challenge).await {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!("stopping the run of challenge {}: {e:?}", challenge.id);
            false
        }
    }
}

/// Stops the participant's instance of a challenge they just finished, when the event says so:
/// a single flag after the flag, a multi flag challenge after its last flag, a Responder after
/// its held flag (its Verifier goes with it). It is the player's own stop, so a shared instance
/// only loses this participant. Returns whether something was stopped; failures are logged.
pub async fn stop_on_solve(state: &AppState, play: &Play, challenge: &ChallengeRow) -> bool {
    if !play.event.stop_on_solve || !challenge.requires_instance {
        return false;
    }
    match crate::jeopardy_store::is_solved(&state.pool, challenge.id, play.scorer.id()).await {
        Ok(true) => {}
        Ok(false) => return false,
        Err(e) => {
            tracing::warn!("stop on solve, challenge {}: {e:?}", challenge.id);
            return false;
        }
    }
    if !stop_live(state, play, challenge).await {
        return false;
    }
    crate::notify::notify(
        state,
        crate::notify::Recipients::Scorer(play.scorer),
        crate::notify::NoticeSpec::new("instance_stopped_on_solve", crate::notify::Severity::Info)
            .event(play.event.id)
            .param("challenge", challenge.title.clone()),
    )
    .await;
    true
}

/// Why a live run must end now, if it must: its time is up, the challenge closed, or the
/// event is over.
async fn due(
    state: &AppState,
    setup: &InstanceSetup,
    row: &InstanceRow,
    now: i64,
) -> Result<Option<InstanceState>, ApiError> {
    if now >= row.expires_at.saturating_add(setup.reap_grace_secs) {
        return Ok(Some(InstanceState::Expired));
    }
    let event = event_store::by_id(&state.pool, row.event_id).await?;
    if matches!(
        event.effective_state(now)?,
        EventState::Ended | EventState::Archived
    ) {
        return Ok(Some(InstanceState::Stopped));
    }
    let challenge = challenge_store::challenge_by_id(&state.pool, row.challenge_id).await?;
    // A challenge taken back to draft keeps no run.
    if challenge.state == "draft" {
        return Ok(Some(InstanceState::Stopped));
    }
    let (_, retire) = challenge.window();
    if retire.is_some_and(|t| now >= t) {
        return Ok(Some(InstanceState::Stopped));
    }
    Ok(None)
}

/// Stops runs that are due and removes containers no live run owns. Safe to call at any time
/// and from several places; failures on one run do not stop the others.
pub async fn reap(state: &AppState) -> Result<usize, ApiError> {
    let result = reap_inner(state).await;
    if state.instance_setup().is_some() {
        state.ops().record_reaper(state.now(), &result);
    }
    result
}

async fn reap_inner(state: &AppState) -> Result<usize, ApiError> {
    let Some(setup) = state.instance_setup() else {
        return Ok(0);
    };
    let now = state.now();
    let mut ended = 0;
    for row in store::live(&state.pool).await? {
        let row = match refresh(state, setup, row.clone()).await {
            Ok(fresh) => fresh,
            Err(_) => row,
        };
        if row.state != "starting" && row.state != "running" {
            continue;
        }
        // A lab host that dies or is removed takes its Verifier with it, so running Responder
        // runs are copied on every pass, not only when they end.
        archive_verify_log_from(state, &row, true).await;
        let Some(outcome) = due(state, setup, &row, now).await? else {
            continue;
        };
        match end_run(state, setup, &row, outcome).await {
            Ok(_) => ended += 1,
            Err(_) => tracing::warn!("instance {} is due but could not be stopped", row.id),
        }
    }
    // Lab networks nobody uses any more go once their instances are gone.
    if let Err(e) = vpn::collect_idle_labs(state).await {
        tracing::warn!("collecting idle labs: {e:?}");
    }
    labs::refresh_health(state).await;
    ended += remove_orphans(state, setup).await?;
    Ok(ended)
}

/// A lab host answers again after failing its health check. Every live run on it is asked about
/// at once, so a run whose instance went away with the host (a reboot, a crash) ends now instead
/// of when its player next looks, and the player can start again. Containers the platform ended
/// while the host was away are removed by the orphan pass. Returns how many runs ended.
pub async fn resync_lab_host(state: &AppState, lab_host_id: i64) -> usize {
    let Ok(setup) = setup(state) else {
        return 0;
    };
    let rows = match store::live_on(&state.pool, Some(lab_host_id)).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!("resync of lab host {lab_host_id}: {e:?}");
            return 0;
        }
    };
    let mut settled = 0;
    for row in rows {
        let id = row.id;
        match refresh(state, setup, row).await {
            Ok(r) if r.state != "running" && r.state != "starting" => settled += 1,
            Ok(_) => {}
            Err(e) => tracing::warn!("resync of instance {id}: {e:?}"),
        }
    }
    settled
}

/// Containers a runtime has that no live run owns: left behind by a crash, or started and then
/// forgotten. Looked for on this machine and on every lab host. The platform decides what should
/// run; a run's row exists before its container does, so one being created is never an orphan.
async fn remove_orphans(state: &AppState, setup: &InstanceSetup) -> Result<usize, ApiError> {
    let tag = crate::run_tag::tag(&state.pool).await?;
    let mut places: Vec<Option<i64>> = vec![None];
    places.extend(
        crate::lab_store::enabled(&state.pool)
            .await?
            .into_iter()
            .map(|l| Some(l.id)),
    );
    let mut removed = 0;
    for place in places {
        let Ok(target) = labs::target(state, setup, place).await else {
            continue;
        };
        // List first, read the runs second: a run's row is written before its container exists,
        // so every container seen here already has its row by the time the rows are read.
        let managed = match target.runtime.list_managed().await {
            Ok(managed) => managed,
            // A lab host that is down is not an orphan hunt; its health shows in Operations.
            Err(e) => {
                tracing::warn!("listing instances ({place:?}): {e}");
                continue;
            }
        };
        let owned = crate::run_tag::owned(
            &tag,
            store::live_on(&state.pool, place)
                .await?
                .iter()
                .map(|r| r.id),
        );
        // Only this platform's own instances: another platform sharing the lab host or the
        // Docker daemon decides about its own.
        for orphan in managed.iter().filter(|m| {
            crate::run_tag::is_ours(&tag, &m.instance_id) && !owned.contains(&m.instance_id)
        }) {
            if target.runtime.stop(&orphan.handle).await.is_ok() {
                tracing::warn!(
                    "removed orphan instance {} ({}) that no live run owns, on {}",
                    orphan.instance_id,
                    orphan.handle,
                    place.map_or("this server".to_owned(), |id| format!("lab host {id}"))
                );
                removed += 1;
            }
        }
    }
    Ok(removed)
}

/// Admin: stop one run regardless of its owner.
pub async fn force_stop(state: &AppState, id: i64) -> Result<InstanceRow, ApiError> {
    Ok(force_stop_checked(state, id).await?.0)
}

/// Like `force_stop`, and says whether the lab host confirmed it (false: the run is over on the
/// platform and the host still has to remove it). A run that was not live answers true.
pub async fn force_stop_checked(
    state: &AppState,
    id: i64,
) -> Result<(InstanceRow, bool), ApiError> {
    let setup = setup(state)?;
    let _guard = state.write_lock.lock().await;
    let row = store::by_id(&state.pool, id).await?;
    let mut confirmed = true;
    if row.state == "running" || row.state == "starting" {
        confirmed = end_run(state, setup, &row, InstanceState::Stopped).await?;
    }
    Ok((store::by_id(&state.pool, id).await?, confirmed))
}

/// Ends every live run of one challenge, whoever owns it, when it goes back to draft. Returns
/// how many ended and how many could not be stopped (the reaper tries those again, because a
/// draft challenge's runs are due).
pub async fn stop_all_of_challenge(state: &AppState, challenge_id: i64) -> (usize, usize) {
    let Some(setup) = state.instance_setup() else {
        return (0, 0);
    };
    let rows = store::live_of_challenge(&state.pool, challenge_id)
        .await
        .unwrap_or_default();
    let (mut ended, mut failed) = (0, 0);
    for row in rows {
        let _guard = state.write_lock.lock().await;
        match end_run(state, setup, &row, InstanceState::Stopped).await {
            Ok(_) => ended += 1,
            Err(e) => {
                failed += 1;
                tracing::warn!(
                    "stopping instance {} of an unpublished challenge: {e:?}",
                    row.id
                );
            }
        }
    }
    (ended, failed)
}

/// Ends everything a participant runs in an event, for a disqualification: their own instances
/// stop and they leave the shared ones (the last one out removes them). Failures are logged,
/// never returned: the caller has already done what mattered. Returns how many were ended.
pub async fn stop_all_of(state: &AppState, event_id: i64, scorer: Scorer) -> usize {
    let Some(setup) = state.instance_setup() else {
        return 0;
    };
    let mut ended = 0;
    let own = store::live_of(&state.pool, event_id, scorer)
        .await
        .unwrap_or_default();
    let shared = store::live_shared_of(&state.pool, event_id, scorer)
        .await
        .unwrap_or_default();
    for item in own {
        let _guard = state.write_lock.lock().await;
        let Ok(row) = store::by_id(&state.pool, item.id).await else {
            continue;
        };
        match end_run(state, setup, &row, InstanceState::Stopped).await {
            Ok(_) => ended += 1,
            Err(e) => tracing::warn!(
                "stopping instance {} of a disqualified player: {e:?}",
                item.id
            ),
        }
    }
    for item in shared {
        let Ok(row) = store::by_id(&state.pool, item.id).await else {
            continue;
        };
        match leave(state, setup, &row, scorer).await {
            Ok(_) => ended += 1,
            Err(e) => tracing::warn!(
                "leaving shared instance {} of a disqualified player: {e:?}",
                item.id
            ),
        }
    }
    ended
}

/// The instance a player has going right now, whichever event it is in, for the header.
pub async fn mine(state: &AppState, user_id: i64) -> Result<Value, ApiError> {
    let now = state.now();
    let row = store::live_of_user(&state.pool, user_id, now).await?;
    Ok(json!({
        "instance": row.map(|(id, challenge_id, title, run_state, slug, expires_at)| json!({
            "id": id,
            "challenge_id": challenge_id,
            "title": title,
            "state": if run_state == "running" { "running" } else { "starting" },
            "event_slug": slug,
            "remaining_secs": (expires_at - now).max(0),
        })),
    }))
}

/// A player's running and starting instances in an event, for the "your instances" list.
pub async fn list_for(state: &AppState, play: &Play) -> Result<Value, ApiError> {
    // With instances switched off there is nothing to list. An error here would be polled by every
    // player page and show up as a server fault in the monitor.
    let Some(setup) = state.instance_setup() else {
        return Ok(json!({ "instances": [] }));
    };
    let now = state.now();
    let mut out = Vec::new();
    // The shared instances this participant has joined, then their own.
    let shared = store::live_shared_of(&state.pool, play.event.id, play.scorer).await?;
    let own = store::live_of(&state.pool, play.event.id, play.scorer).await?;
    for row in shared.into_iter().chain(own) {
        let state_name = if row.expires_at <= now {
            InstanceState::Expired
        } else if row.state == "running" {
            InstanceState::Running
        } else {
            InstanceState::Starting
        };
        let shown = state_name == InstanceState::Running && row.host_port.is_some();
        let host = row
            .lab_ip
            .clone()
            .or_else(|| row.public_host.clone())
            .unwrap_or_else(|| setup.public_host.clone());
        out.push(json!({
            "id": row.id,
            "challenge_id": row.challenge_id,
            "title": row.title,
            "state": state_name.as_str(),
            "shared": row.shared,
            "network": if row.lab_ip.is_some() { "vpn" } else { "published" },
            "host": shown.then_some(host),
            "machine": row.machine,
            "port": (shown && listed(row.machine, row.lab_ip.as_deref())).then_some(row.host_port).flatten(),
            "services": if shown && listed(row.machine, row.lab_ip.as_deref()) { services(row.extra_ports.as_deref(), row.host_port) } else { json!([]) },
            "remaining_secs": (row.expires_at - now).max(0),
        }));
    }
    Ok(json!({ "instances": out }))
}
