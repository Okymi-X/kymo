//! Scoreboard and progress views. Ranking and values come from kymo-jeopardy.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use kymo_core::{Permission, Role, scoreboard_visible};
use kymo_jeopardy::units::Label;
use kymo_jeopardy::{Step, progression, rank};
use serde::{Deserialize, Serialize};

use std::marker::PhantomData;

use crate::auth::{Account, MaybeCaller, needs};
use crate::challenge_store::ChallengeRow;
use crate::error::ApiError;
use crate::event_store::{self, EventRow};
use crate::jeopardy_store::{self, Board, Scorer};
use crate::progress::{self, ChallengeUnits, Counter};
use crate::state::AppState;
use crate::submit::play_context;
use crate::team_store;

/// Rows a scoreboard page holds, and the most a caller may ask for. The first page is the top 100.
const BOARD_PAGE: i64 = 100;

#[derive(Deserialize)]
pub struct BoardQuery {
    matrix: Option<bool>,
    /// From 1. A page past the end is empty.
    page: Option<i64>,
    per_page: Option<i64>,
}

#[derive(Serialize)]
pub struct BoardRow {
    rank: u32,
    participant_id: i64,
    kind: &'static str,
    name: String,
    avatar_seed: String,
    points: i64,
    /// Units done: flags found and questions answered on the challenges that count.
    done: u32,
    last_solve_at: Option<i64>,
    /// With `matrix`: the challenges with every unit done.
    solved: Option<Vec<i64>>,
}

#[derive(Serialize)]
pub struct MatrixChallenge {
    id: i64,
    title: String,
    category_id: i64,
}

#[derive(Serialize)]
pub struct ScoreboardOut {
    event_id: i64,
    mode: String,
    public: bool,
    /// Units of the released, visible challenges: what every row's `done` is out of.
    total: u32,
    /// What the units are called: `flags`, or `answers` once a DFIR challenge counts.
    unit: Label,
    /// This page of the ranking, best first.
    rows: Vec<BoardRow>,
    /// Everyone on the board, so the page can say "101 to 200 of 640".
    participants: u32,
    page: u32,
    per_page: u32,
    /// The caller's own row wherever it falls, so a player on page 6 still sees their rank.
    mine: Option<BoardRow>,
    challenges: Option<Vec<MatrixChallenge>>,
    /// Set while the public board is frozen: the moment it shows.
    frozen_at: Option<i64>,
}

/// The moment a viewer's board is frozen at, if it is. Staff who may see unpublished boards
/// always see the live one, and a freeze lifts when the event ends.
pub(crate) async fn freeze_for(
    state: &AppState,
    event: &EventRow,
    settings: &jeopardy_store::JeopardySettings,
    caller: Option<crate::auth::Caller>,
) -> Result<Option<i64>, ApiError> {
    let Some(at) = settings.freeze_at else {
        return Ok(None);
    };
    let now = state.now();
    let live = matches!(
        event.effective_state(now)?,
        kymo_core::EventState::Live | kymo_core::EventState::Paused
    );
    if now < at || !live {
        return Ok(None);
    }
    let role = caller.map_or(Role::Visitor, |c| c.role);
    if state.can(role, Permission::ViewHiddenScoreboard).await? {
        return Ok(None);
    }
    Ok(Some(at))
}

fn kind_of(event: &EventRow) -> &'static str {
    if event.mode == "team" { "team" } else { "user" }
}

async fn jeopardy_by_slug(state: &AppState, slug: &str) -> Result<EventRow, ApiError> {
    let event = event_store::by_slug(&state.pool, slug).await?;
    if event.kind != "jeopardy" {
        return Err(ApiError::NotFound);
    }
    Ok(event)
}

/// The event behind a scoreboard URL, if this caller may see its scoreboard: the same rule for
/// the table and the chart.
async fn visible_event(
    state: &AppState,
    caller: Option<crate::auth::Caller>,
    slug: &str,
) -> Result<EventRow, ApiError> {
    let event = jeopardy_by_slug(state, slug).await?;
    let role = caller.map_or(Role::Visitor, |c| c.role);
    let manages = state.can(role, Permission::ManageChallenges).await?;
    if event.state == "draft" && !manages {
        return Err(ApiError::NotFound);
    }
    let sees_hidden = state.can(role, Permission::ViewHiddenScoreboard).await?;
    if !scoreboard_visible(event.scoreboard_public, sees_hidden) {
        let registered = match caller.and_then(|c| c.user_id) {
            Some(user_id) => jeopardy_store::scorer_of(&state.pool, &event, user_id)
                .await
                .is_ok(),
            None => false,
        };
        if !registered && !manages {
            return Err(ApiError::Denied("the scoreboard is not public yet".into()));
        }
    }
    Ok(event)
}

pub async fn scoreboard(
    MaybeCaller(caller): MaybeCaller,
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<BoardQuery>,
) -> Result<Json<ScoreboardOut>, ApiError> {
    let event = visible_event(&state, caller, &slug).await?;
    let mut board = Board::clone(&*Board::cached(&state, &event).await?);
    let settings = jeopardy_store::settings(&state.pool, event.id).await?;
    let frozen_at = freeze_for(&state, &event, &settings, caller).await?;
    if let Some(cutoff) = frozen_at {
        board.freeze_at(cutoff);
    }
    let ranked = rank(
        &settings.board_config(),
        &board.participants,
        &board.challenges,
        &board.solves,
    );
    let matrix = query.matrix.unwrap_or(false);
    let kind = kind_of(&event);
    let now = state.now();
    let counter = Counter::new(&board, now);
    let done = counter.by_participant();
    let per_page = query.per_page.unwrap_or(BOARD_PAGE).clamp(1, BOARD_PAGE);
    let page = query.page.unwrap_or(1).max(1);
    let start = usize::try_from((page - 1).saturating_mul(per_page)).unwrap_or(usize::MAX);
    let per = usize::try_from(per_page).unwrap_or(1);
    let make = |row: &kymo_jeopardy::Row| {
        let name = board
            .names
            .get(&row.participant)
            .cloned()
            .unwrap_or_default();
        let id = i64::try_from(row.participant).unwrap_or_default();
        BoardRow {
            rank: row.rank,
            participant_id: id,
            kind,
            avatar_seed: name.clone(),
            name,
            points: row.points,
            done: done.get(&row.participant).map_or(0, |u| u.done),
            last_solve_at: row.last_solve_at,
            solved: matrix.then(|| counter.completed(row.participant)),
        }
    };
    let participants = u32::try_from(ranked.len()).unwrap_or(u32::MAX);
    let rows: Vec<BoardRow> = ranked.iter().skip(start).take(per).map(&make).collect();
    // The caller's own place, so a player far down the board still sees it.
    let mine = match caller.and_then(|c| c.user_id) {
        Some(user_id) => jeopardy_store::scorer_of(&state.pool, &event, user_id)
            .await
            .ok()
            .and_then(|scorer| {
                let me = u64::try_from(scorer.id()).unwrap_or_default();
                ranked.iter().find(|r| r.participant == me).map(make)
            }),
        None => None,
    };
    let challenges = matrix.then(|| {
        board
            .catalog
            .iter()
            .filter(|c| progress::counts_now(c, now))
            .map(|c| MatrixChallenge {
                id: c.id,
                title: c.title.clone(),
                category_id: c.category_id,
            })
            .collect()
    });
    Ok(Json(ScoreboardOut {
        event_id: event.id,
        mode: event.mode,
        public: event.scoreboard_public,
        total: counter.total(),
        unit: counter.label(),
        rows,
        participants,
        page: u32::try_from(page).unwrap_or(u32::MAX),
        per_page: u32::try_from(per_page).unwrap_or(BOARD_PAGE as u32),
        mine,
        challenges,
        frozen_at,
    }))
}

/// One challenge a participant has started: units done out of its own, and points so far.
#[derive(Serialize)]
pub struct ChallengeProgressOut {
    challenge_id: i64,
    title: String,
    done: u32,
    total: u32,
    points: i64,
    hints_cost: i64,
    /// When the latest unit was done.
    at: i64,
}

fn challenge_lines(
    by_id: &HashMap<i64, &ChallengeRow>,
    list: Vec<ChallengeUnits>,
) -> Vec<ChallengeProgressOut> {
    list.into_iter()
        .map(|c| ChallengeProgressOut {
            title: by_id
                .get(&c.challenge_id)
                .map(|row| row.title.clone())
                .unwrap_or_default(),
            challenge_id: c.challenge_id,
            done: c.units.done,
            total: c.units.total,
            points: c.points,
            hints_cost: c.hints_cost,
            at: c.last_at,
        })
        .collect()
}

#[derive(Serialize)]
pub struct ProgressOut {
    participant_id: i64,
    kind: &'static str,
    name: String,
    rank: Option<u32>,
    points: i64,
    /// Units done over the units of the released, visible challenges.
    done: u32,
    total: u32,
    unit: Label,
    challenges: Vec<ChallengeProgressOut>,
}

fn titles(rows: &[ChallengeRow]) -> HashMap<i64, &ChallengeRow> {
    rows.iter().map(|c| (c.id, c)).collect()
}

pub async fn progress(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Json<ProgressOut>, ApiError> {
    let play = play_context(&state, &slug, player.id).await?;
    let board = Board::cached(&state, &play.event).await?;
    let settings = jeopardy_store::settings(&state.pool, play.event.id).await?;
    let ranked = rank(
        &settings.board_config(),
        &board.participants,
        &board.challenges,
        &board.solves,
    );
    let me = u64::try_from(play.scorer.id()).unwrap_or_default();
    let own = ranked.iter().find(|r| r.participant == me);
    let counter = Counter::new(&board, state.now());
    let mine: Vec<kymo_jeopardy::Solve> = board
        .solves
        .iter()
        .filter(|s| s.participant == me)
        .copied()
        .collect();
    let lines = counter
        .breakdown(&[me], &mine)
        .remove(&me)
        .map(|b| b.challenges)
        .unwrap_or_default();
    let done = lines.iter().map(|c| c.units.done).sum();
    Ok(Json(ProgressOut {
        participant_id: play.scorer.id(),
        kind: play.scorer.kind(),
        name: board.names.get(&me).cloned().unwrap_or_default(),
        rank: own.map(|r| r.rank),
        points: own.map_or(0, |r| r.points),
        done,
        total: counter.total(),
        unit: counter.label(),
        challenges: challenge_lines(&titles(&board.catalog), lines),
    }))
}

#[derive(Deserialize)]
pub struct TeamQuery {
    event: String,
}

#[derive(Serialize)]
pub struct MemberOut {
    user_id: i64,
    username: String,
    display_name: String,
    points: i64,
    challenges: Vec<ChallengeProgressOut>,
}

#[derive(Serialize)]
pub struct TeamProgressOut {
    team: ProgressOut,
    members: Vec<MemberOut>,
}

/// Team total and each teammate's part of it. Members only; everyone else gets 404.
pub async fn team_progress(
    Account(player, _): Account<needs::PlayEvent>,
    State(state): State<AppState>,
    Path(team_id): Path<i64>,
    Query(query): Query<TeamQuery>,
) -> Result<Json<TeamProgressOut>, ApiError> {
    if !team_store::is_member(&state.pool, team_id, player.id).await? {
        return Err(ApiError::NotFound);
    }
    let play = play_context(&state, &query.event, player.id)
        .await
        .map_err(|_| ApiError::NotFound)?;
    if play.scorer != Scorer::Team(team_id) {
        return Err(ApiError::NotFound);
    }
    let viewer = player.id;
    let Json(team) = progress(
        Account(player, PhantomData),
        State(state.clone()),
        Path(query.event.clone()),
    )
    .await?;
    let board = Board::cached(&state, &play.event).await?;
    let by_id = titles(&board.catalog);
    let counter = Counter::new(&board, state.now());
    let row = team_store::by_id(&state.pool, team_id).await?;
    let view = team_store::view(&state.pool, row, viewer).await?;
    let member_ids: Vec<u64> = view
        .members
        .iter()
        .filter_map(|m| u64::try_from(m.user_id).ok())
        .collect();
    let mut breakdown = counter.breakdown(&member_ids, &board.member_solves(team_id));
    let members = view
        .members
        .iter()
        .map(|m| {
            let mine = u64::try_from(m.user_id)
                .ok()
                .and_then(|id| breakdown.remove(&id))
                .unwrap_or(progress::Breakdown {
                    points: 0,
                    challenges: Vec::new(),
                });
            MemberOut {
                user_id: m.user_id,
                username: m.username.clone(),
                display_name: m.display_name.clone(),
                points: mine.points,
                challenges: challenge_lines(&by_id, mine.challenges),
            }
        })
        .collect();
    Ok(Json(TeamProgressOut { team, members }))
}

#[derive(Deserialize)]
pub struct TimelineQuery {
    top: Option<usize>,
}

#[derive(Serialize)]
pub struct SeriesOut {
    participant_id: i64,
    name: String,
    avatar_seed: String,
    rank: u32,
    points: i64,
    steps: Vec<Step>,
}

#[derive(Serialize)]
pub struct TimelineOut {
    event_id: i64,
    mode: String,
    /// The left edge of the chart, unix seconds.
    from: i64,
    /// The right edge: now, or the end of the event once it is over.
    to: i64,
    series: Vec<SeriesOut>,
}

const DEFAULT_TOP: usize = 10;
const MAX_TOP: usize = 20;

/// How the best participants' totals grew over time, for the chart. Same visibility rule and
/// the same valuing as the table, so each line ends on the total shown there.
pub async fn timeline(
    MaybeCaller(caller): MaybeCaller,
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<TimelineQuery>,
) -> Result<Json<TimelineOut>, ApiError> {
    let event = visible_event(&state, caller, &slug).await?;
    let mut board = Board::clone(&*Board::cached(&state, &event).await?);
    let settings = jeopardy_store::settings(&state.pool, event.id).await?;
    if let Some(cutoff) = freeze_for(&state, &event, &settings, caller).await? {
        board.freeze_at(cutoff);
    }
    let ranked = rank(
        &settings.board_config(),
        &board.participants,
        &board.challenges,
        &board.solves,
    );
    let mut steps = progression(&board.participants, &board.challenges, &board.solves);
    let top = query.top.unwrap_or(DEFAULT_TOP).clamp(1, MAX_TOP);
    let series: Vec<SeriesOut> = ranked
        .into_iter()
        .filter_map(|row| {
            let list = steps.remove(&row.participant)?;
            let name = board
                .names
                .get(&row.participant)
                .cloned()
                .unwrap_or_default();
            Some(SeriesOut {
                participant_id: i64::try_from(row.participant).unwrap_or_default(),
                avatar_seed: name.clone(),
                name,
                rank: row.rank,
                points: row.points,
                steps: list,
            })
        })
        .take(top)
        .collect();
    let now = state.now();
    let first = series
        .iter()
        .filter_map(|s| s.steps.first().map(|st| st.at))
        .min();
    let last = series
        .iter()
        .filter_map(|s| s.steps.last().map(|st| st.at))
        .max();
    let to = match event.ends_at {
        Some(end) if end < now => end,
        _ => now,
    }
    .max(last.unwrap_or(0));
    let from = event
        .starts_at
        .filter(|s| *s <= to)
        .unwrap_or(first.unwrap_or(to));
    let from = first.map_or(from, |f| from.min(f));
    Ok(Json(TimelineOut {
        event_id: event.id,
        mode: event.mode,
        from,
        to,
        series,
    }))
}

/// A CSV cell that cannot be read as a spreadsheet formula and cannot break the row.
fn csv_cell(value: &str) -> String {
    let mut text = value.replace(['\r', '\n'], " ");
    if text.starts_with(['=', '+', '-', '@', '\t']) {
        text.insert(0, '\'');
    }
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The live ranking as CSV for organizers, regardless of any freeze.
pub async fn export_csv(
    who: crate::auth::Require<crate::auth::needs::ManageEvents>,
    State(state): State<AppState>,
    Path(event_id): Path<i64>,
) -> Result<axum::response::Response, ApiError> {
    use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
    use axum::response::IntoResponse;
    let event = crate::event_store::by_id(&state.pool, event_id).await?;
    if event.kind != "jeopardy" {
        return Err(ApiError::NotFound);
    }
    let board = Board::cached(&state, &event).await?;
    crate::monitor_store::record(
        &state,
        &who.0,
        "scoreboard_export",
        "event",
        event.id,
        "csv",
    )
    .await;
    let settings = jeopardy_store::settings(&state.pool, event.id).await?;
    // Players see a frozen board while this export is live; the file name says so.
    let frozen = freeze_for(&state, &event, &settings, None).await?.is_some();
    let ranked = rank(
        &settings.board_config(),
        &board.participants,
        &board.challenges,
        &board.solves,
    );
    let counter = Counter::new(&board, state.now());
    let units = counter.by_participant();
    let total = counter.total();
    // `done` and `total` count units (flags and DFIR answers), like the scoreboard.
    let mut out = String::from("rank,name,points,done,total,last_solve_at\r\n");
    for row in ranked {
        let name = board
            .names
            .get(&row.participant)
            .cloned()
            .unwrap_or_default();
        out.push_str(&format!(
            "{},{},{},{},{},{}\r\n",
            row.rank,
            csv_cell(&name),
            row.points,
            units.get(&row.participant).map_or(0, |u| u.done),
            total,
            row.last_solve_at.map_or(String::new(), |t| t.to_string()),
        ));
    }
    Ok((
        [
            (CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (
                CONTENT_DISPOSITION,
                format!(
                    "attachment; filename=\"{}-scoreboard{}.csv\"",
                    event.slug,
                    if frozen { "-live" } else { "" }
                ),
            ),
        ],
        out,
    )
        .into_response())
}
