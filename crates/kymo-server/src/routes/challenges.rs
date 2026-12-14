//! Player side of Jeopardy: the challenge board, hints, downloads and flag submission.
//! The flag, its pattern and the scoring settings are never part of these responses.

use std::collections::HashMap;
use std::convert::Infallible;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_core::Stream;
use kymo_core::{EventState, can_submit, can_view_challenges};
use kymo_jeopardy::{Verdict, current_value};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::auth::{Account, ClientIp, needs};
use crate::challenge_store::{self as store, CategoryRow};
use crate::error::ApiError;
use crate::event_store;
use crate::jeopardy_store::{self, Board};
use crate::state::AppState;
use crate::submit::{self, Attempt, challenge_of, open_for_play, play_context, released};

#[derive(Serialize)]
struct HintOut {
    id: i64,
    cost: i64,
    unlocked: bool,
    content: Option<String>,
}

#[derive(Serialize)]
struct AttachmentOut {
    id: i64,
    name: String,
    mime: String,
    size: i64,
    sha256: String,
    url: String,
}

#[derive(Serialize)]
struct FlagFormatOut {
    prefix: String,
    suffix: String,
}

#[derive(Serialize)]
struct ChallengeOut {
    id: i64,
    category_id: i64,
    title: String,
    description: String,
    /// Who made it, when the organizer chose to credit someone.
    #[serde(skip_serializing_if = "String::is_empty")]
    author: String,
    /// What a solve is worth right now, before this participant's hint costs.
    points: i64,
    solved: bool,
    solved_at: Option<i64>,
    solved_by: u32,
    /// "open" accepts submissions, "closed" is shown but does not (retired, paused, ended), and
    /// "locked" waits for another challenge to be solved: only its title and points are shown.
    status: &'static str,
    locked: bool,
    /// What unlocks a locked challenge. The title is given only when players can see that
    /// challenge themselves.
    requires: Option<RequiresOut>,
    release_at: Option<i64>,
    retire_at: Option<i64>,
    flag_format: FlagFormatOut,
    max_attempts: Option<i64>,
    attempts_remaining: Option<u32>,
    requires_instance: bool,
    /// A Responder: players fix the machine and a Verifier releases the flag.
    responder: bool,
    /// Flags in all, and how many this participant has found. More than one only for a
    /// challenge with several flags. Names and labels are never sent.
    flags_total: u32,
    flags_found: u32,
    /// Where its instance runs (the challenge's own choice, else the event's): which VPN profile it needs.
    lab_host_id: Option<i64>,
    /// `flag` (also instance backed) or `dfir`, answered question by question.
    kind: String,
    /// A coding challenge's languages, sample tests and limits. Hidden tests are never here.
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<Value>,
    items: Vec<ItemOut>,
    hints: Vec<HintOut>,
    attachments: Vec<AttachmentOut>,
}

#[derive(Serialize)]
struct RequiresOut {
    id: i64,
    title: Option<String>,
}

#[derive(Serialize)]
struct ItemOut {
    id: i64,
    question: String,
    points: i64,
    solved: bool,
    attempts_remaining: Option<u32>,
    /// What the answer should look like, for the answer box. Empty when there is no hint.
    answer_format: String,
}

#[derive(Serialize)]
pub struct ChallengeList {
    event: Value,
    categories: Vec<CategoryRow>,
    challenges: Vec<ChallengeOut>,
}

fn view_gate(effective: EventState) -> Result<(), ApiError> {
    can_view_challenges(effective).map_err(|denied| ApiError::Conflict(denied.message().into()))
}

/// The board players see: frozen at the freeze time when the event has one. While the board is
/// frozen, solve counts, decayed points and solver lists stay at the freeze too.
async fn public_board(
    state: &AppState,
    event: &crate::event_store::EventRow,
    settings: &jeopardy_store::JeopardySettings,
    caller: crate::auth::Caller,
    board: &std::sync::Arc<jeopardy_store::Board>,
) -> Result<std::sync::Arc<jeopardy_store::Board>, ApiError> {
    Ok(
        match crate::routes::scoreboard::freeze_for(state, event, settings, Some(caller)).await? {
            Some(cutoff) => {
                let mut frozen = jeopardy_store::Board::clone(board);
                frozen.freeze_at(cutoff);
                std::sync::Arc::new(frozen)
            }
            None => std::sync::Arc::clone(board),
        },
    )
}

/// Who solved a challenge and when, for players, when the organizer allowed it for the event.
/// Reads the board as players see it, so a freeze holds it too.
pub async fn solvers(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path((slug, id)): Path<(String, i64)>,
    axum::extract::Query(q): axum::extract::Query<super::admin_challenges::SolversQuery>,
) -> Result<Json<Value>, ApiError> {
    let play = play_context(&state, &slug, player.id).await?;
    view_gate(play.effective)?;
    let settings = jeopardy_store::settings(&state.pool, play.event.id).await?;
    if !settings.show_solvers {
        return Err(ApiError::Forbidden);
    }
    let row = store::challenge_by_id(&state.pool, id)
        .await
        .map_err(|_| ApiError::NotFound)?;
    if row.event_id != play.event.id || row.state == "draft" {
        return Err(ApiError::NotFound);
    }
    released(&row, state.now())?;
    let board = Board::cached(&state, &play.event).await?;
    let caller = crate::auth::Caller {
        user_id: Some(player.id),
        role: player.role,
    };
    let public = public_board(&state, &play.event, &settings, caller, &board).await?;
    Ok(Json(super::admin_challenges::solver_page(
        &public, id, q.page, q.per_page,
    )))
}

pub async fn list(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<ChallengeList>, ApiError> {
    let play = play_context(&state, &slug, player.id).await?;
    view_gate(play.effective)?;
    let now = state.now();
    let event_id = play.event.id;
    let board = Board::cached(&state, &play.event).await?;
    // While the board is frozen, solve counts and decayed points stay at the freeze too: a tile
    // that kept counting would tell everyone that someone scored. The player's own solves
    // still show, from the live board.
    let settings = jeopardy_store::settings(&state.pool, event_id).await?;
    let caller = crate::auth::Caller {
        user_id: Some(player.id),
        role: player.role,
    };
    let public = public_board(&state, &play.event, &settings, caller, &board).await?;
    let counts = public.counts();
    let hints = store::hints_of_event(&state.pool, event_id).await?;
    let files = store::attachments_of_event(&state.pool, event_id).await?;
    let unlocked = jeopardy_store::unlocked_hints(&state.pool, play.scorer).await?;
    let solved_at: HashMap<i64, i64> = board
        .solves_of(play.scorer.id())
        .map(|s| (s.challenge_id, s.at))
        .collect();
    let answered = jeopardy_store::items_solved(&state.pool, event_id, play.scorer).await?;
    let all_items = crate::duel_store::items_of_event(&state.pool, event_id).await?;
    let found_flags = crate::flag_set::found_counts(&state.pool, event_id, play.scorer).await?;
    let mut flag_totals: HashMap<i64, u32> = HashMap::new();
    for flag in store::flag_rows_of_event(&state.pool, event_id).await? {
        *flag_totals.entry(flag.challenge_id).or_default() += 1;
    }
    let codes = crate::code::configs_of_event(&state.pool, event_id).await?;
    // Attempts used, for every challenge and question at once: this list is the most asked of the
    // whole event, and a query per challenge made each call cost dozens.
    let attempts = jeopardy_store::attempts_by_challenge(&state.pool, play.scorer).await?;
    let item_attempts = jeopardy_store::item_attempts_by_item(&state.pool, play.scorer).await?;
    let mut challenges = Vec::new();
    // In a pooled event, the participant's own host (given now if they have none), worked out
    // once for every challenge that needs no particular tag. A pool that cannot place them yet
    // (no hosts, all full) shows no host; starting says why.
    let mut home: Option<Option<i64>> = None;
    for row in store::challenges(&state.pool, event_id).await? {
        if row.state == "draft" || released(&row, now).is_err() {
            continue;
        }
        let dfir = row.kind == "dfir";
        let mut items = Vec::new();
        if dfir {
            for item in all_items.iter().filter(|i| i.challenge_id == row.id) {
                let used = item_attempts.get(&item.id).copied().unwrap_or(0);
                items.push(ItemOut {
                    id: item.id,
                    question: item.question.clone(),
                    points: item.points,
                    answer_format: item.answer_format.clone(),
                    solved: answered.contains_key(&item.id),
                    attempts_remaining: item
                        .max_attempts
                        .and_then(|m| u32::try_from(m).ok())
                        .map(|m| m.saturating_sub(used)),
                });
            }
        }
        let all_answered = dfir && !items.is_empty() && items.iter().all(|i| i.solved);
        let solved_by = if dfir {
            // Participants who answered every question.
            let ids: Vec<u64> = all_items
                .iter()
                .filter(|i| i.challenge_id == row.id)
                .map(|i| jeopardy_store::ITEM_BASE + i.id as u64)
                .collect();
            let mut per: HashMap<u64, usize> = HashMap::new();
            for s in public.solves.iter().filter(|s| ids.contains(&s.challenge)) {
                *per.entry(s.participant).or_default() += 1;
            }
            u32::try_from(
                per.values()
                    .filter(|n| **n == ids.len() && !ids.is_empty())
                    .count(),
            )
            .unwrap_or(0)
        } else {
            counts.get(&(row.id as u64)).copied().unwrap_or(0)
        };
        let attempts_remaining = match row.max_attempts {
            Some(_) => {
                let used = attempts.get(&row.id).copied().unwrap_or(0);
                row.attempt_cap().remaining(used)
            }
            None => None,
        };
        let host = if !row.requires_instance || !play.event.pooled() {
            row.host(play.event.lab_host_id)
        } else if row.lab_host_id.is_none() {
            // Every challenge without its own pin runs on the participant's one host.
            match home {
                Some(h) => h,
                None => {
                    let h = crate::placement::host_of(&state, &play.event, play.scorer)
                        .await
                        .ok()
                        .flatten();
                    home = Some(h);
                    h
                }
            }
        } else {
            crate::placement::host_for(&state, &play.event, play.scorer, &row)
                .await
                .ok()
                .flatten()
        };
        let solved = if dfir {
            all_answered
        } else {
            solved_at.contains_key(&row.id)
        };
        let blocker = submit::blocking_parent(&state, &play, &row).await?;
        // A participant who is not continuing sees every challenge closed, like one that waits for a parent.
        let locked = blocker.is_some() || play.round_locked;
        let requires = blocker.map(|parent| RequiresOut {
            id: parent.id,
            title: submit::visible(&parent, now).then(|| parent.title.clone()),
        });
        // The parent was just checked, so only the time and state rules are left to ask. While
        // no round runs, everything is closed until the next one starts.
        let status = if locked {
            "locked"
        } else if !play.disqualified
            && !play.between_rounds
            && can_submit(play.effective, Some(row.window()), now).is_ok()
        {
            "open"
        } else {
            "closed"
        };
        challenges.push(ChallengeOut {
            points: current_value(&row.scoring, solved_by),
            solved,
            locked,
            requires,
            solved_at: if dfir {
                all_answered
                    .then(|| answered.values().copied().max())
                    .flatten()
            } else {
                solved_at.get(&row.id).copied()
            },
            kind: row.kind.clone(),
            // What a locked challenge asks stays hidden until it opens.
            code: if locked {
                None
            } else {
                codes.get(&row.id).map(crate::code::CodeConfig::for_player)
            },
            items: if locked { Vec::new() } else { items },
            solved_by,
            status,
            flag_format: FlagFormatOut {
                prefix: row.flag_prefix.clone(),
                suffix: row.flag_suffix.clone(),
            },
            attempts_remaining,
            hints: hints
                .iter()
                .filter(|h| h.challenge_id == row.id && !locked)
                .map(|h| {
                    let open = unlocked.contains(&h.id);
                    HintOut {
                        id: h.id,
                        cost: h.cost,
                        unlocked: open,
                        content: open.then(|| h.content.clone()),
                    }
                })
                .collect(),
            attachments: files
                .iter()
                .filter(|a| a.challenge_id == row.id && !locked)
                .map(|a| AttachmentOut {
                    id: a.id,
                    name: a.name.clone(),
                    mime: a.mime.clone(),
                    size: a.size,
                    sha256: a.sha256.clone(),
                    url: format!(
                        "/api/v1/events/{slug}/challenges/{}/attachments/{}",
                        row.id, a.id
                    ),
                })
                .collect(),
            id: row.id,
            category_id: row.category_id,
            title: row.title,
            description: if locked {
                String::new()
            } else {
                row.description
            },
            author: row.author,
            release_at: row.release_at,
            retire_at: row.retire_at,
            max_attempts: row.max_attempts,
            requires_instance: row.requires_instance,
            responder: row.responder,
            flags_total: if row.multi_flag {
                flag_totals.get(&row.id).copied().unwrap_or(1)
            } else {
                1
            },
            flags_found: if row.multi_flag {
                found_flags.get(&row.id).copied().unwrap_or(0)
            } else {
                u32::from(solved_at.contains_key(&row.id))
            },
            lab_host_id: host,
        });
    }
    Ok(Json(ChallengeList {
        event: json!({
            "id": event_id,
            "slug": play.event.slug,
            "name": play.event.name,
            "mode": play.event.mode,
            "effective_state": play.effective,
            "round_locked": play.round_locked,
            "between_rounds": play.between_rounds,
            "show_solvers": settings.show_solvers,
        }),
        categories: store::categories(&state.pool, event_id).await?,
        challenges,
    }))
}

pub async fn unlock_hint(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path((slug, challenge_id, hint_id)): Path<(String, i64, i64)>,
) -> Result<Json<Value>, ApiError> {
    let play = play_context(&state, &slug, player.id).await?;
    let now = state.now();
    let _guard = state.write_lock.lock().await;
    let challenge = challenge_of(&state, &play, challenge_id).await?;
    released(&challenge, now)?;
    open_for_play(&state, &play, &challenge, now).await?;
    let hint = store::hint_by_id(&state.pool, hint_id).await?;
    if hint.challenge_id != challenge.id {
        return Err(ApiError::NotFound);
    }
    if jeopardy_store::is_solved(&state.pool, challenge.id, play.scorer.id()).await? {
        return Err(ApiError::Conflict("already solved".into()));
    }
    let fresh = jeopardy_store::unlock_hint(&state.pool, play.scorer, hint.id, now).await?;
    Ok(Json(json!({
        "hint_id": hint.id,
        "cost": hint.cost,
        "content": hint.content,
        "newly_unlocked": fresh,
    })))
}

pub async fn download(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path((slug, challenge_id, attachment_id)): Path<(String, i64, i64)>,
) -> Result<Response, ApiError> {
    let play = crate::submit::play_context_any(&state, &slug, player.id).await?;
    if play.round_locked {
        return Err(ApiError::RoundLocked);
    }
    if play.between_rounds {
        return Err(ApiError::Conflict(submit::BETWEEN_ROUNDS.into()));
    }
    view_gate(play.effective)?;
    let challenge = challenge_of(&state, &play, challenge_id).await?;
    released(&challenge, state.now())?;
    crate::duel::player_gate(&state, &play.event, challenge.id, player.id, false).await?;
    if submit::blocking_parent(&state, &play, &challenge)
        .await?
        .is_some()
    {
        return Err(ApiError::Conflict(
            "this challenge is locked until another one is solved".into(),
        ));
    }
    let meta = store::attachment_meta(&state.pool, attachment_id).await?;
    if meta.challenge_id != challenge.id {
        return Err(ApiError::NotFound);
    }
    let mut data = store::attachment_data(&state.pool, attachment_id).await?;
    if meta.template {
        // Each participant's own flags go into their copy; the same ones every time they ask.
        let values = crate::flag_set::participant_values(
            &state.pool,
            challenge.id,
            play.scorer,
            state.now(),
        )
        .await?;
        let text = String::from_utf8_lossy(&data).into_owned();
        data = kymo_jeopardy::template::render(&text, &values).into_bytes();
    }
    let disposition =
        HeaderValue::from_str(&content_disposition(&meta.name)).map_err(|_| ApiError::Internal)?;
    let mime = HeaderValue::from_str(&meta.mime).map_err(|_| ApiError::Internal)?;
    let mut response = data.into_response();
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, mime);
    headers.insert(CONTENT_DISPOSITION, disposition);
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if meta.template {
        headers.insert(
            axum::http::header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        );
    }
    Ok(response)
}

#[derive(Deserialize)]
pub struct SubmitBody {
    flag: String,
}

pub async fn submit(
    Account(player, _): Account<needs::SubmitFlag>,
    ClientIp(ip): ClientIp,
    State(state): State<AppState>,
    Path((slug, challenge_id)): Path<(String, i64)>,
    Json(body): Json<SubmitBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    // A blank answer is a slip, not a guess: it never uses up a limited attempt.
    if body.flag.trim().is_empty() {
        return Err(ApiError::BadRequest("enter a flag".into()));
    }
    let play = play_context(&state, &slug, player.id).await?;
    let challenge = challenge_of(&state, &play, challenge_id).await?;
    let attempt = Attempt {
        user_id: player.id,
        ip: ip.to_string(),
        flag: &body.flag,
    };
    let outcome = submit::run(&state, &play, &challenge, &attempt).await?;
    // After the submission is recorded and its lock released: a failed stop never fails it.
    let stopped = outcome.verdict == Verdict::Correct
        && crate::instances::stop_on_solve(&state, &play, &challenge).await;
    let mut answer = json!({
        "verdict": submit::verdict_str(outcome.verdict),
        "correct": outcome.verdict == Verdict::Correct,
        "points": outcome.points,
        "attempts_remaining": outcome.attempts_remaining,
    });
    if let Some((found, total)) = outcome.flags {
        answer["flags_found"] = json!(found);
        answer["flags_total"] = json!(total);
    }
    if let Some(notice) = outcome.sharing {
        answer["sharing"] = json!(notice);
    }
    if stopped {
        answer["instance_stopped"] = json!(true);
    }
    Ok((StatusCode::OK, Json(answer)))
}

/// Answers one question of a DFIR challenge.
pub async fn submit_item(
    Account(player, _): Account<needs::SubmitFlag>,
    ClientIp(ip): ClientIp,
    State(state): State<AppState>,
    Path((slug, challenge_id, item_id)): Path<(String, i64, i64)>,
    Json(body): Json<SubmitBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    // A blank answer is a slip, not a guess: it never uses up a limited attempt.
    if body.flag.trim().is_empty() {
        return Err(ApiError::BadRequest("enter a flag".into()));
    }
    let play = play_context(&state, &slug, player.id).await?;
    let challenge = challenge_of(&state, &play, challenge_id).await?;
    let attempt = Attempt {
        user_id: player.id,
        ip: ip.to_string(),
        flag: &body.flag,
    };
    let outcome = submit::run_item(&state, &play, &challenge, item_id, &attempt).await?;
    Ok((
        StatusCode::OK,
        Json(json!({
            "verdict": submit::verdict_str(outcome.verdict),
            "correct": outcome.verdict == Verdict::Correct,
            "points": outcome.points,
            "attempts_remaining": outcome.attempts_remaining,
        })),
    ))
}

/// Server sent events for an event: a message each time the board changes.
pub async fn stream(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let row = event_store::by_slug(&state.pool, &slug).await?;
    if row.stored_state()? == EventState::Draft {
        return Err(ApiError::NotFound);
    }
    let stream = BroadcastStream::new(state.events.subscribe()).filter_map(move |msg| match msg {
        Ok(changed) if changed == slug => {
            Some(Ok(Event::default().event("update").data("changed")))
        }
        _ => None,
    });
    Ok(Sse::new(crate::shutdown::until_shutdown(stream)).keep_alive(KeepAlive::default()))
}

/// `attachment` with an ASCII fallback name and the real name in UTF-8 (RFC 6266 and 5987), so a
/// browser saves "مرحبا.svg" under its own name.
pub fn content_disposition(name: &str) -> String {
    let fallback: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}
