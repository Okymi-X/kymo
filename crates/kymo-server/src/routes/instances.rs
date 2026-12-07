//! Instance endpoints: players run their own container for a challenge, admins see and stop
//! any run. Rules and ordering live in `crate::instances`.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::auth::{Account, ClientIp, Player, Require, needs};
use crate::error::ApiError;
use crate::event_store;
use crate::instance_store;
use crate::instances;
use crate::state::AppState;
use crate::submit::{challenge_of, play_context_any, released};

/// The player's current instance in any event, for the header. None when they have none.
pub async fn mine(
    Account(player, _): Account<needs::StartInstance>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(instances::mine(&state, player.id).await?))
}

async fn context(
    state: &AppState,
    player: &Player,
    slug: &str,
    challenge_id: i64,
    starting: bool,
) -> Result<(crate::submit::Play, crate::challenge_store::ChallengeRow), ApiError> {
    let play = play_context_any(state, slug, player.id).await?;
    let challenge = challenge_of(state, &play, challenge_id).await?;
    released(&challenge, state.now())?;
    // In a tournament only the players of a match the challenge is assigned to may use it.
    crate::duel::player_gate(state, &play.event, challenge.id, player.id, starting).await?;
    Ok((play, challenge))
}

/// Writes who started, restarted or stopped what, from which address, whether or not it worked.
/// A failure here never fails the player's action: the record is for the organizer.
async fn record(
    state: &AppState,
    player: &Player,
    ip: &ClientIp,
    action: &str,
    slug: &str,
    challenge: &crate::challenge_store::ChallengeRow,
    outcome: &Result<Value, ApiError>,
) {
    // Where the run lives is not in the player's view; the organizer wants it in the record.
    let lab_host = match outcome.as_ref().ok().and_then(|v| v["id"].as_i64()) {
        Some(id) => instance_store::by_id(&state.pool, id)
            .await
            .ok()
            .and_then(|r| r.lab_host_id)
            .map_or("local".to_owned(), |l| l.to_string()),
        None => "-".to_owned(),
    };
    let (action, detail) = match outcome {
        Ok(view) => (
            action.to_owned(),
            format!(
                "event={slug} challenge={} \"{}\" run={} lab_host={} address={}:{}",
                challenge.id,
                challenge.title,
                view["id"],
                lab_host,
                view["host"].as_str().unwrap_or("-"),
                view["port"]
                    .as_i64()
                    .map_or("-".to_owned(), |p| p.to_string()),
            ),
        ),
        Err(e) => (
            format!("{action}_failed"),
            format!(
                "event={slug} challenge={} \"{}\" error={e:?}",
                challenge.id, challenge.title
            ),
        ),
    };
    let _ = crate::monitor_store::audit_from(
        &state.pool,
        state.now(),
        Some(player.id),
        "player",
        Some(&ip.0.to_string()),
        &action,
        "challenge",
        challenge.id,
        &detail,
    )
    .await;
}

pub async fn show(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path((slug, id)): Path<(String, i64)>,
) -> Result<Json<Value>, ApiError> {
    let (play, challenge) = context(&state, &player, &slug, id, false).await?;
    Ok(Json(instances::current(&state, &play, &challenge).await?))
}

pub async fn start(
    Account(player, _): Account<needs::StartInstance>,
    ip: ClientIp,
    State(state): State<AppState>,
    Path((slug, id)): Path<(String, i64)>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (play, challenge) = context(&state, &player, &slug, id, true).await?;
    let outcome = instances::start(&state, &play, &challenge, player.id).await;
    record(
        &state,
        &player,
        &ip,
        "instance_start",
        &slug,
        &challenge,
        &outcome,
    )
    .await;
    let shown = outcome?;
    // The run the player already had is not a new one.
    let status = if shown["resumed"] == true {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(shown)))
}

pub async fn restart(
    Account(player, _): Account<needs::StartInstance>,
    ip: ClientIp,
    State(state): State<AppState>,
    Path((slug, id)): Path<(String, i64)>,
) -> Result<Json<Value>, ApiError> {
    let (play, challenge) = context(&state, &player, &slug, id, true).await?;
    let outcome = instances::restart(&state, &play, &challenge, player.id).await;
    record(
        &state,
        &player,
        &ip,
        "instance_restart",
        &slug,
        &challenge,
        &outcome,
    )
    .await;
    Ok(Json(outcome?))
}

pub async fn stop(
    Account(player, _): Account<needs::PlayEvent>,
    ip: ClientIp,
    State(state): State<AppState>,
    Path((slug, id)): Path<(String, i64)>,
) -> Result<Json<Value>, ApiError> {
    let (play, challenge) = context(&state, &player, &slug, id, false).await?;
    let outcome = instances::stop(&state, &play, &challenge).await;
    record(
        &state,
        &player,
        &ip,
        "instance_stop",
        &slug,
        &challenge,
        &outcome,
    )
    .await;
    Ok(Json(outcome?))
}

/// How an organizer narrows the instances of an event. Times are unix seconds.
#[derive(Debug, Default, serde::Deserialize)]
pub struct AdminListQuery {
    /// Only runs the platform still counts as live (starting or running).
    #[serde(default)]
    pub live: bool,
    /// Runs that were going at some point between `from` and `to`.
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// A player, team, challenge or run number.
    pub q: Option<String>,
    /// Only runs that read as this state.
    pub state: Option<String>,
    /// From 1.
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

/// Runs an admin page holds when it does not say, and the most it may ask for.
const ADMIN_PAGE: i64 = 50;
const ADMIN_PAGE_MAX: i64 = 100;

impl AdminListQuery {
    fn search(&self, now: i64) -> instance_store::Search {
        let per_page = self.per_page.unwrap_or(ADMIN_PAGE).clamp(1, ADMIN_PAGE_MAX);
        let page = self.page.unwrap_or(1).max(1);
        instance_store::Search {
            live_only: self.live,
            from: self.from,
            to: self.to,
            text: self.q.clone(),
            state: self.state.clone(),
            now,
            limit: per_page,
            offset: (page - 1).saturating_mul(per_page),
        }
    }
}

pub async fn admin_list(
    _: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(event_id): Path<i64>,
    Query(query): Query<AdminListQuery>,
) -> Result<Json<Value>, ApiError> {
    event_store::by_id(&state.pool, event_id).await?;
    let now = state.now();
    let search = query.search(now);
    let found = instance_store::search_for_event(&state.pool, event_id, &search).await?;
    let (rows, total) = (found.rows, found.total);
    let verify = crate::verify_store::summaries(&state.pool, event_id).await?;
    let mut list: Vec<Value> = Vec::with_capacity(rows.len());
    for run in &rows {
        let r = &run.row;
        let state_name = r
            .record()
            .map(|rec| kymo_instances::effective_state(&rec, now).as_str())
            .unwrap_or("failed");
        let username = &run.username;
        let team = if r.scorer_kind == "team" {
            run.team_name.clone()
        } else {
            None
        };
        let title = &run.challenge_title;
        // A shared instance belongs to nobody: `username` is who started it, `users` who is on
        // it now (the starter may have left, for example after a solve).
        let users: Vec<String> = if r.scorer_kind == "shared" {
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT COALESCE(u.username, t.name) FROM instance_user iu LEFT JOIN user u ON iu.scorer_kind = 'user' AND u.id = iu.scorer_id LEFT JOIN player_team t ON iu.scorer_kind = 'team' AND t.id = iu.scorer_id WHERE iu.instance_id = ? ORDER BY iu.joined_at",
            )
            .bind(r.id)
            .fetch_all(&state.pool)
            .await?
            .into_iter()
            .flatten()
            .collect()
        } else {
            Vec::new()
        };
        list.push(json!({
            "shared": r.scorer_kind == "shared",
            "users": users,
            "id": r.id,
            "challenge_id": r.challenge_id,
            "challenge_title": title,
            "participant": { "kind": r.scorer_kind, "id": r.scorer_id, "team": team },
            "user_id": r.user_id,
            "username": username,
            "state": state_name,
            // Still counted as live by the platform (a run past its time that the host could not
            // be asked to stop reads "expired" but is still live until it is ended).
            "live": r.state == "starting" || r.state == "running",
            "host_port": r.host_port,
            "started_at": r.started_at,
            "expires_at": r.expires_at,
            "stopped_at": r.stopped_at,
            "verify": verify.get(&r.id).map(crate::verify_store::Summary::to_json),
        }));
    }
    Ok(Json(json!({
        "instances": list,
        "total": total,
        "live_total": found.live,
        "page": search.offset / search.limit + 1,
        "per_page": search.limit,
    })))
}

/// Which runs to stop at once: the ones picked, or every live run that matches a search.
#[derive(Debug, Default, serde::Deserialize)]
pub struct StopMany {
    /// The runs picked in the list.
    #[serde(default)]
    pub ids: Vec<i64>,
    /// Instead of picking: every live run of the event (narrowed by `from`, `to` and `q`).
    #[serde(default)]
    pub all_live: bool,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub q: Option<String>,
}

/// Admin: stop many runs of an event. A run the lab host could not be asked about is ended on the
/// platform anyway and counted in `left_to_host`, which the host removes when it is reachable.
pub async fn admin_stop_many(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(event_id): Path<i64>,
    Json(body): Json<StopMany>,
) -> Result<Json<Value>, ApiError> {
    event_store::by_id(&state.pool, event_id).await?;
    if !body.all_live && body.ids.is_empty() {
        return Err(ApiError::BadRequest(
            "pick some instances, or stop every live one".into(),
        ));
    }
    let ids: Vec<i64> = if body.all_live {
        let search = instance_store::Search {
            live_only: true,
            from: body.from,
            to: body.to,
            text: body.q.clone(),
            state: None,
            now: state.now(),
            limit: 2000,
            offset: 0,
        };
        instance_store::search_for_event(&state.pool, event_id, &search)
            .await?
            .rows
            .into_iter()
            .map(|r| r.row.id)
            .collect()
    } else {
        body.ids.clone()
    };
    let (mut stopped, mut left_to_host, mut skipped) = (0_u32, 0_u32, 0_u32);
    let mut failed: Vec<Value> = Vec::new();
    for id in ids {
        // Only runs of this event: the page cannot be used to stop another event's runs.
        match instance_store::by_id(&state.pool, id).await {
            Ok(row) if row.event_id == event_id => {}
            _ => {
                skipped += 1;
                continue;
            }
        }
        match instances::force_stop_checked(&state, id).await {
            Ok((row, confirmed)) => {
                if row.state == "stopped" || row.state == "expired" {
                    stopped += 1;
                    if !confirmed {
                        left_to_host += 1;
                    }
                    let _ = crate::monitor_store::audit(
                        &state.pool,
                        state.now(),
                        Some(&who.0),
                        "instance_stop",
                        "instance",
                        id,
                        if confirmed {
                            "bulk"
                        } else {
                            "bulk, host not reached"
                        },
                    )
                    .await;
                } else {
                    skipped += 1;
                }
            }
            Err(e) => failed.push(json!({ "id": id, "error": format!("{e:?}") })),
        }
    }
    Ok(Json(json!({
        "stopped": stopped,
        "left_to_host": left_to_host,
        "skipped": skipped,
        "failed": failed,
    })))
}

pub async fn admin_stop(
    who: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row = instances::force_stop(&state, id).await?;
    crate::monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "instance_stop",
        "instance",
        id,
        "",
    )
    .await?;
    Ok(Json(json!({ "id": row.id, "state": row.state })))
}

pub async fn admin_reap(
    _: Require<needs::ManageEvents>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "ended": instances::reap(&state).await? })))
}

pub async fn list(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let play = crate::submit::play_context(&state, &slug, player.id).await?;
    Ok(Json(instances::list_for(&state, &play).await?))
}

/// The flags generated for one run, for an organizer checking a machine by hand. Reading them is
/// audited, like revealing a submitted value.
pub async fn admin_flags(
    who: Require<needs::ManageChallenges>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let row = instance_store::by_id(&state.pool, id).await?;
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT f.name, f.label, i.value FROM instance_flag i JOIN challenge_flag f ON f.id = i.flag_id WHERE i.instance_id = ? ORDER BY f.position, f.id",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let mut flags: Vec<Value> = rows
        .into_iter()
        .map(|(name, label, value)| json!({ "name": name, "label": label, "value": value }))
        .collect();
    // A static Responder holds the challenge's own flag.
    let challenge = crate::challenge_store::challenge_by_id(&state.pool, row.challenge_id).await?;
    if flags.is_empty()
        && challenge.responder
        && let kymo_jeopardy::FlagSpec::Static { value } = &challenge.flag
    {
        flags.push(json!({ "name": "flag", "label": "", "value": value }));
    }
    crate::monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "instance_flags_viewed",
        "instance",
        id,
        "",
    )
    .await?;
    Ok(Json(json!({ "flags": flags })))
}

/// What the Verifier of a run recorded: which check ran, when, and what it said. For organizers
/// only: players never see check output. Read from the platform's own copy, so it is still there
/// after the instance has ended.
pub async fn admin_verify_log(
    _: Require<needs::ManageEvents>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "log": instances::verify_log(&state, id).await? }),
    ))
}

/// The participant's lab server in an event that spreads players over several, with how full
/// every server of the event is, so they can decide whether moving is worth it.
pub async fn lab_view(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let play = play_context_any(&state, &slug, player.id).await?;
    Ok(Json(
        crate::placement::view(&state, &play.event, play.scorer).await?,
    ))
}

#[derive(serde::Deserialize)]
pub struct SwitchBody {
    lab_host_id: i64,
}

/// Moves the participant (their whole team in a team event) to another lab server of the event.
pub async fn lab_switch(
    Account(player, _): Account<needs::StartInstance>,
    ip: ClientIp,
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Json(body): Json<SwitchBody>,
) -> Result<Json<Value>, ApiError> {
    let play = play_context_any(&state, &slug, player.id).await?;
    let ip = ip.0.to_string();
    crate::placement::switch(
        &state,
        &play.event,
        play.scorer,
        body.lab_host_id,
        crate::placement::Mover::Participant {
            user_id: player.id,
            ip: &ip,
        },
    )
    .await?;
    Ok(Json(
        crate::placement::view(&state, &play.event, play.scorer).await?,
    ))
}
