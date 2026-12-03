//! Rounds (manches) inside a Jeopardy event: setting them up, starting and ending each one, and
//! locking the participants who do not continue. Releasing challenges stays a manual step in the
//! challenge list, as before. Locking closes the challenges to a participant; it never removes
//! them: their solves, their score and their view of the event stay.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use kymo_jeopardy::rank;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Require, needs};
use crate::error::ApiError;
use crate::event_store::{self, EventRow};
use crate::jeopardy_store::Scorer;
use crate::jeopardy_store::{self, Board};
use crate::notify::{self, NoticeSpec, Recipients, Severity};
use crate::rounds::{self, RoundInput};
use crate::state::AppState;

/// Tells a participant they continue (`round_advanced`) or do not (`round_out`).
async fn tell(
    state: &AppState,
    event: &EventRow,
    scorer: Scorer,
    kind: &'static str,
    round: &str,
    next: &str,
) {
    let spec = NoticeSpec::new(
        kind,
        if kind == "round_out" {
            Severity::Warning
        } else {
            Severity::Info
        },
    )
    .event(event.id)
    .param("round", round)
    .param("next", next)
    .link(notify::event_link(&event.kind, &event.slug))
    .dedupe(format!("{kind}:{}:{round}", event.id));
    notify::notify(state, Recipients::Scorer(scorer), spec).await;
}

async fn jeopardy(state: &AppState, id: i64) -> Result<EventRow, ApiError> {
    let event = event_store::by_id(&state.pool, id).await?;
    if event.kind != "jeopardy" {
        return Err(ApiError::BadRequest(
            "rounds are for Jeopardy events".into(),
        ));
    }
    Ok(event)
}

/// The setup, the clock of every round, and who is locked.
async fn overview(state: &AppState, event: &EventRow) -> Result<Value, ApiError> {
    let enabled = rounds::enabled(&state.pool, event.id).await?;
    let list = rounds::list(&state.pool, event.id).await?;
    let now = state.now();
    let locked: Vec<(i64, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT p.id, COALESCE(u.display_name, t.name), p.locked_at, p.locked_after_round FROM event_participant p LEFT JOIN user u ON u.id = p.user_id LEFT JOIN player_team t ON t.id = p.team_id WHERE p.event_id = ? AND p.locked_at IS NOT NULL ORDER BY p.locked_at, p.id",
    )
    .bind(event.id)
    .fetch_all(&state.pool)
    .await?;
    let participants = event_store::participants(&state.pool, event.id).await?;
    let playing = participants
        .iter()
        .filter(|p| p.disqualified_at.is_none() && p.locked_at.is_none())
        .count();
    Ok(json!({
        "enabled": enabled,
        "lock_late": rounds::lock_late_enabled(&state.pool, event.id).await?,
        "rounds": list.iter().map(|r| json!({
            "number": r.number,
            "name": r.name,
            "minutes": r.minutes,
            "scheduled_at": r.scheduled_at,
            "keep_top": r.keep_top,
            "min_flags": r.min_flags,
            "started_at": r.started_at,
            "ended_at": r.ended_at,
            "closed_at": r.closed_at,
            "begun_at": r.begun(now).then(|| r.begins_at()).flatten(),
            "ends_at": r.ends_at().filter(|_| r.begun(now)),
        })).collect::<Vec<_>>(),
        "running": rounds::current(&list, now).map(|r| r.number),
        "playing": playing,
        "locked": locked.iter().map(|(id, name, at, after)| json!({
            "participant_id": id, "name": name, "locked_at": at, "after_round": after,
        })).collect::<Vec<_>>(),
    }))
}

pub async fn show(
    _: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let event = jeopardy(&state, id).await?;
    Ok(Json(overview(&state, &event).await?))
}

#[derive(Deserialize)]
pub struct ConfigBody {
    enabled: bool,
    /// Lock players who register after a round with a cut is over. Left out, it stays as it was.
    #[serde(default)]
    lock_late: Option<bool>,
    #[serde(default)]
    rounds: Vec<RoundInput>,
}

pub async fn configure(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ConfigBody>,
) -> Result<Json<Value>, ApiError> {
    let _guard = state.write_lock.lock().await;
    let event = jeopardy(&state, id).await?;
    rounds::configure(&state.pool, id, body.enabled, body.lock_late, &body.rounds).await?;
    crate::monitor_store::record(
        &state,
        &who.0,
        "rounds_config",
        "event",
        id,
        &if body.enabled {
            format!("{} rounds", body.rounds.len())
        } else {
            "off".to_owned()
        },
    )
    .await;
    state.notify(&event.slug);
    Ok(Json(overview(&state, &event).await?))
}

pub async fn start(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path((id, number)): Path<(i64, i64)>,
) -> Result<Json<Value>, ApiError> {
    let _guard = state.write_lock.lock().await;
    let event = jeopardy(&state, id).await?;
    rounds::start(&state.pool, id, number, state.now()).await?;
    // Starting a round ends the one before it, whose challenges are then retired.
    rounds::close_over(&state, id).await?;
    crate::monitor_store::record(
        &state,
        &who.0,
        "round_start",
        "event",
        id,
        &number.to_string(),
    )
    .await;
    state.notify(&event.slug);
    Ok(Json(overview(&state, &event).await?))
}

pub async fn end(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path((id, number)): Path<(i64, i64)>,
) -> Result<Json<Value>, ApiError> {
    let _guard = state.write_lock.lock().await;
    let event = jeopardy(&state, id).await?;
    rounds::end(&state.pool, id, number, state.now()).await?;
    rounds::close_over(&state, id).await?;
    crate::monitor_store::record(
        &state,
        &who.0,
        "round_end",
        "event",
        id,
        &number.to_string(),
    )
    .await;
    state.notify(&event.slug);
    Ok(Json(overview(&state, &event).await?))
}

#[derive(Deserialize)]
pub struct LockBody {
    /// Only say who would be locked.
    #[serde(default)]
    dry_run: bool,
}

/// The round a lock by hand is recorded against: the one running, else the latest that began.
async fn round_of_lock(state: &AppState, event_id: i64) -> Result<Option<i64>, ApiError> {
    let list = rounds::list(&state.pool, event_id).await?;
    let now = state.now();
    Ok(rounds::current(&list, now)
        .map(|r| r.number)
        .or_else(|| list.iter().filter(|r| r.begun(now)).map(|r| r.number).max()))
}

/// Locks everyone who does not continue after this round: outside its top places (by the
/// scoreboard), or under its minimum of flags found in all, whichever it sets. A participant
/// must meet both conditions to continue. Players already locked stay locked.
pub async fn lock_below(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path((id, number)): Path<(i64, i64)>,
    Json(body): Json<LockBody>,
) -> Result<Json<Value>, ApiError> {
    let guard = state.write_lock.lock().await;
    let event = jeopardy(&state, id).await?;
    if !rounds::enabled(&state.pool, id).await? {
        return Err(ApiError::Conflict(
            "rounds are not turned on for this event".into(),
        ));
    }
    let round = rounds::list(&state.pool, id)
        .await?
        .into_iter()
        .find(|r| r.number == number)
        .ok_or(ApiError::NotFound)?;
    let keep = u32::try_from(round.keep_top.unwrap_or(0)).unwrap_or(0);
    let min_flags = u32::try_from(round.min_flags.unwrap_or(0)).unwrap_or(0);
    if keep == 0 && min_flags == 0 {
        return Err(ApiError::Conflict(
            "set the places that continue, or a minimum of flags, for this round first".into(),
        ));
    }
    let board = Board::load(&state.pool, &event).await?;
    let settings = jeopardy_store::settings(&state.pool, id).await?;
    let ranked = rank(
        &settings.board_config(),
        &board.participants,
        &board.challenges,
        &board.solves,
    );
    let keep_ids: std::collections::HashSet<i64> = ranked
        .iter()
        .filter(|r| keep == 0 || r.rank <= keep)
        .filter_map(|r| i64::try_from(r.participant).ok())
        .collect();
    // Flags found in all: every solve is one flag (or one answered question).
    let mut found: std::collections::HashMap<u64, u32> = std::collections::HashMap::new();
    for solve in &board.solves {
        *found.entry(solve.participant).or_default() += 1;
    }
    let mut continuing = Vec::new();
    let mut moving: Vec<Scorer> = Vec::new();
    let mut to_lock = Vec::new();
    let mut below_minimum = Vec::new();
    for p in event_store::participants(&state.pool, id).await? {
        if p.disqualified_at.is_some() {
            continue;
        }
        let board_id = p.team_id.or(p.user_id).unwrap_or_default();
        let flags = u64::try_from(board_id)
            .ok()
            .and_then(|id| found.get(&id).copied())
            .unwrap_or(0);
        let in_places = keep_ids.contains(&board_id);
        let enough = flags >= min_flags;
        if in_places && enough {
            if p.locked_at.is_none() {
                moving.push(match (p.team_id, p.user_id) {
                    (Some(t), _) => Scorer::Team(t),
                    (None, Some(u)) => Scorer::User(u),
                    _ => continue,
                });
            }
            continuing.push(p.name);
        } else if p.locked_at.is_none() {
            if in_places {
                below_minimum.push(p.name.clone());
            }
            to_lock.push((p.id, p.name));
        }
    }
    if !body.dry_run {
        let after = Some(number);
        let now = state.now();
        let mut out = Vec::new();
        for (participant, _) in &to_lock {
            rounds::set_locked(&state.pool, id, *participant, true, after, now).await?;
            if let Some(scorer) = rounds::scorer_of_row(&state.pool, id, *participant).await? {
                out.push(scorer);
            }
        }
        // Both groups hear it: those who move on, and those who do not.
        let all = rounds::list(&state.pool, id).await?;
        let this = round.label();
        let next = all
            .iter()
            .find(|r| r.number == number + 1)
            .map_or_else(|| "the next stage".to_owned(), |r| r.label());
        for scorer in &moving {
            tell(&state, &event, *scorer, "round_advanced", &this, &next).await;
        }
        for (participant, _) in &to_lock {
            if let Some(scorer) = rounds::scorer_of_row(&state.pool, id, *participant).await? {
                tell(&state, &event, scorer, "round_out", &this, &next).await;
            }
        }
        crate::monitor_store::record(
            &state,
            &who.0,
            "players_locked",
            "event",
            id,
            &format!(
                "round {number}: top {keep}, at least {min_flags} flags, locked {}",
                to_lock.len()
            ),
        )
        .await;
        state.notify(&event.slug);
        // The locks are written and nobody locked can start anything now. Their instances stop
        // after the write lock is released: stopping one takes that lock itself, and a tokio
        // Mutex is not re-entrant, so stopping under it would wait forever.
        drop(guard);
        for scorer in out {
            crate::instances::stop_all_of(&state, id, scorer).await;
        }
    }
    Ok(Json(json!({
        "dry_run": body.dry_run,
        "round": number,
        "keep": keep,
        "min_flags": min_flags,
        "below_minimum": below_minimum,
        "continuing": continuing,
        "locked": to_lock.iter().map(|(_, n)| n).collect::<Vec<_>>(),
    })))
}

pub async fn unlock_all(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let _guard = state.write_lock.lock().await;
    let event = jeopardy(&state, id).await?;
    let n = rounds::unlock_all(&state.pool, id).await?;
    crate::monitor_store::record(
        &state,
        &who.0,
        "players_unlocked",
        "event",
        id,
        &n.to_string(),
    )
    .await;
    state.notify(&event.slug);
    Ok(Json(overview(&state, &event).await?))
}

/// Locks one participant, for a player the scoreboard does not decide.
pub async fn lock_one(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path((id, participant)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    let guard = state.write_lock.lock().await;
    let event = jeopardy(&state, id).await?;
    let after = round_of_lock(&state, id).await?;
    if !rounds::set_locked(&state.pool, id, participant, true, after, state.now()).await? {
        return Err(ApiError::NotFound);
    }
    let scorer = rounds::scorer_of_row(&state.pool, id, participant).await?;
    if let Some(scorer) = scorer {
        let list = rounds::list(&state.pool, id).await?;
        let label = after
            .and_then(|n| list.iter().find(|r| r.number == n))
            .map_or_else(|| "this round".to_owned(), |r| r.label());
        tell(
            &state,
            &event,
            scorer,
            "round_out",
            &label,
            "the next stage",
        )
        .await;
    }
    crate::monitor_store::record(
        &state,
        &who.0,
        "player_locked",
        "event",
        id,
        &participant.to_string(),
    )
    .await;
    state.notify(&event.slug);
    // Stopping an instance takes the write lock itself (not re-entrant): release it first.
    drop(guard);
    if let Some(scorer) = scorer {
        crate::instances::stop_all_of(&state, id, scorer).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn unlock_one(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path((id, participant)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    let _guard = state.write_lock.lock().await;
    let event = jeopardy(&state, id).await?;
    if !rounds::set_locked(&state.pool, id, participant, false, None, state.now()).await? {
        return Err(ApiError::NotFound);
    }
    crate::monitor_store::record(
        &state,
        &who.0,
        "player_unlocked",
        "event",
        id,
        &participant.to_string(),
    )
    .await;
    state.notify(&event.slug);
    Ok(StatusCode::NO_CONTENT)
}
