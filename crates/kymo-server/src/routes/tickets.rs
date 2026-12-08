//! Reports: what a signed in player sends to the organizers, and what the organizers do with it.
//! The player routes only ever reach the caller's own reports; the staff routes need the
//! `handle_reports` permission and, to take or hand over a report, an account of their own.

use std::collections::HashSet;
use std::str::FromStr;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use kymo_core::{Permission, Role};

use crate::auth::{Caller, ClientIp, Player, Staff, needs};
use crate::error::ApiError;
use crate::monitor_store as audit;
use crate::notify::{NoticeSpec, Recipients, Severity, notify};
use crate::state::AppState;
use crate::ticket_store::{self as store, Filter, Resolver, View};

const PAGE: i64 = 50;
const PAGE_MAX: i64 = 100;

fn bounds(page: Option<i64>, per_page: Option<i64>) -> (i64, i64, i64) {
    let per = per_page.unwrap_or(PAGE).clamp(1, PAGE_MAX);
    let page = page.unwrap_or(1).max(1);
    (page, per, (page - 1).saturating_mul(per))
}

/// The ticket link a notice carries: a path on this site that opens the help drawer.
fn help_link(id: i64) -> String {
    format!("/events?help={id}")
}

fn inbox_link(id: i64) -> String {
    format!("/organizer/help?open={id}")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewIn {
    category: String,
    subject: String,
    body: String,
    event_id: Option<i64>,
    challenge_id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyIn {
    body: String,
}

#[derive(Deserialize)]
pub struct MineQuery {
    history: Option<bool>,
    page: Option<i64>,
    per_page: Option<i64>,
}

/// A player's own action goes in the audit log with the address it came from.
async fn audit_player(
    state: &AppState,
    player: &Player,
    ip: std::net::IpAddr,
    action: &str,
    id: i64,
    detail: &str,
) -> Result<(), ApiError> {
    audit::audit_from(
        &state.pool,
        state.now(),
        Some(player.id),
        player.role.as_str(),
        Some(&ip.to_string()),
        action,
        "report",
        id,
        detail,
    )
    .await
}

/// Tells staff a report is waiting: the owner when someone has it, every handler otherwise.
async fn tell_staff(state: &AppState, owner: Option<i64>, escalated: bool, id: i64) {
    match owner {
        Some(owner) => {
            let spec = NoticeSpec::new("ticket_player_reply", Severity::Info)
                .link(inbox_link(id))
                .dedupe(format!("ticket_player_reply:{id}"))
                .persist(false);
            notify(state, Recipients::User(owner), spec).await;
        }
        None => {
            // A report forwarded to the admins is only theirs to answer.
            let (who, key) = if escalated {
                (Permission::ManageSettings, "ticket_new_admin")
            } else {
                (Permission::HandleTickets, "ticket_new")
            };
            let spec = NoticeSpec::new("ticket_new", Severity::Info)
                .link("/organizer/help")
                .dedupe(key)
                .persist(false);
            notify(state, Recipients::Permission(who), spec).await;
        }
    }
}

pub async fn create(
    ClientIp(ip): ClientIp,
    player: Player,
    State(state): State<AppState>,
    Json(input): Json<NewIn>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let new = store::NewReport {
        category: store::category(&input.category)?,
        subject: store::clean(&input.subject, store::SUBJECT_MAX, "the subject", false)?,
        body: store::clean(&input.body, store::BODY_MAX, "the message", true)?,
        event_id: input.event_id,
        challenge_id: input.challenge_id,
    };
    let opened = store::open(&state.pool, state.now(), player.id, new).await?;
    let action = if opened.existing {
        "ticket_message"
    } else {
        "ticket_open"
    };
    audit_player(&state, &player, ip, action, opened.id, &input.category).await?;
    let row = store::of_player(&state.pool, player.id, opened.id).await?;
    tell_staff(
        &state,
        row.assignee_id,
        row.escalated_at.is_some(),
        opened.id,
    )
    .await;
    let status = if opened.existing {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((
        status,
        Json(json!({ "id": opened.id, "existing": opened.existing })),
    ))
}

pub async fn mine(
    player: Player,
    State(state): State<AppState>,
    Query(query): Query<MineQuery>,
) -> Result<Json<Value>, ApiError> {
    let (page, per_page, offset) = bounds(query.page, query.per_page);
    let list = store::player_list(
        &state.pool,
        player.id,
        query.history.unwrap_or(false),
        per_page,
        offset,
    )
    .await?;
    let unread = store::unread_count(&state.pool, player.id).await?;
    Ok(Json(json!({
        "items": list.items,
        "total": list.total,
        "page": page,
        "per_page": per_page,
        "unread": unread,
    })))
}

pub async fn unread(
    player: Player,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let unread = store::unread_count(&state.pool, player.id).await?;
    Ok(Json(json!({ "unread": unread })))
}

pub async fn show(
    player: Player,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    store::of_player(&state.pool, player.id, id).await?;
    store::mark_seen(&state.pool, player.id, id).await?;
    let report = store::player_one(&state.pool, player.id, id).await?;
    let messages = store::thread(&state.pool, id, false).await?;
    let can_reopen = report.state == "resolved"
        && report
            .resolved_at
            .is_some_and(|at| state.now() - at <= store::REOPEN_WINDOW);
    Ok(Json(
        json!({ "report": report, "messages": messages, "can_reopen": can_reopen }),
    ))
}

pub async fn reply(
    player: Player,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<BodyIn>,
) -> Result<Json<Value>, ApiError> {
    let body = store::clean(&input.body, store::BODY_MAX, "the message", true)?;
    let row = store::player_message(&state.pool, state.now(), player.id, id, &body).await?;
    tell_staff(&state, row.assignee_id, row.escalated_at.is_some(), id).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn close(
    ClientIp(ip): ClientIp,
    player: Player,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    store::of_player(&state.pool, player.id, id).await?;
    store::resolve(&state.pool, state.now(), id, Resolver::Player, "").await?;
    audit_player(&state, &player, ip, "ticket_resolve_by_player", id, "").await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn reopen(
    ClientIp(ip): ClientIp,
    player: Player,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    store::of_player(&state.pool, player.id, id).await?;
    let row = store::reopen(&state.pool, state.now(), id, Some(player.id), None).await?;
    audit_player(&state, &player, ip, "ticket_reopen_by_player", id, "").await?;
    tell_staff(&state, row.assignee_id, row.escalated_at.is_some(), id).await;
    Ok(Json(json!({ "ok": true })))
}

// Staff

#[derive(Deserialize)]
pub struct InboxQuery {
    view: Option<String>,
    event: Option<i64>,
    challenge: Option<i64>,
    category: Option<String>,
    q: Option<String>,
    page: Option<i64>,
    per_page: Option<i64>,
}

fn me(caller: &Caller) -> Result<i64, ApiError> {
    caller.user_id.ok_or_else(|| {
        ApiError::Denied(
            "sign in with your own account to take, release or hand over a report".into(),
        )
    })
}

/// True for an admin: the people reports are forwarded to. A referee or monitor is not.
async fn is_admin(state: &AppState, caller: &Caller) -> Result<bool, ApiError> {
    state.can(caller.role, Permission::ManageSettings).await
}

/// A report forwarded to the admins is theirs alone to take, answer or resolve.
async fn may_act(state: &AppState, caller: &Caller, id: i64) -> Result<(), ApiError> {
    if is_admin(state, caller).await? {
        return Ok(());
    }
    if store::by_id(&state.pool, id).await?.escalated_at.is_some() {
        return Err(ApiError::Denied(
            "this report was forwarded to the admins: only they can act on it".into(),
        ));
    }
    Ok(())
}

/// A staff row with its context as JSON and no raw text column.
fn staff_row(item: store::StaffListed) -> Value {
    let context = store::context_value(&item.context);
    let mut value = serde_json::to_value(&item).unwrap_or_else(|_| json!({}));
    if let Some(map) = value.as_object_mut() {
        map.insert("context".into(), context);
    }
    value
}

pub async fn inbox(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Query(query): Query<InboxQuery>,
) -> Result<Json<Value>, ApiError> {
    let (page, per_page, offset) = bounds(query.page, query.per_page);
    let term = match query.q.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(q) => Some(store::clean(q, 100, "the search", false)?),
    };
    let category = match query.category.as_deref() {
        None | Some("") => None,
        Some(c) => Some(store::category(c)?.to_owned()),
    };
    let filter = Filter {
        view: View::parse(query.view.as_deref())?,
        event_id: query.event,
        challenge_id: query.challenge,
        category,
        q: term,
        me: staff.0.user_id.unwrap_or(0),
        admin: is_admin(&state, &staff.0).await?,
    };
    let list = store::staff_list(&state.pool, state.now(), &filter, per_page, offset).await?;
    Ok(Json(json!({
        "items": list.items.into_iter().map(staff_row).collect::<Vec<_>>(),
        "total": list.total,
        "page": page,
        "per_page": per_page,
    })))
}

pub async fn summary(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let admin = is_admin(&state, &staff.0).await?;
    let summary = store::summary(&state.pool, staff.0.user_id.unwrap_or(0), admin).await?;
    Ok(Json(json!(summary)))
}

pub async fn groups(
    _: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({ "groups": store::groups(&state.pool).await? })))
}

pub async fn staff_show(
    _: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let report = store::staff_one(&state.pool, state.now(), id).await?;
    let messages = store::thread(&state.pool, id, true).await?;
    Ok(Json(
        json!({ "report": staff_row(report), "messages": messages }),
    ))
}

async fn staff_audit(
    state: &AppState,
    caller: &Caller,
    action: &str,
    id: i64,
    detail: &str,
) -> Result<(), ApiError> {
    audit::audit(
        &state.pool,
        state.now(),
        Some(caller),
        action,
        "report",
        id,
        detail,
    )
    .await
}

pub async fn take(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let who = me(&staff.0)?;
    may_act(&state, &staff.0, id).await?;
    store::take(&state.pool, state.now(), who, id).await?;
    staff_audit(&state, &staff.0, "ticket_take", id, "").await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn release(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let who = me(&staff.0)?;
    let force = state.can(staff.0.role, Permission::ManageSettings).await?;
    store::release(&state.pool, state.now(), who, id, force).await?;
    staff_audit(&state, &staff.0, "ticket_release", id, "").await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssignIn {
    user_id: i64,
}

pub async fn assign(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<AssignIn>,
) -> Result<Json<Value>, ApiError> {
    let who = me(&staff.0)?;
    let target: Option<(String, bool)> =
        sqlx::query_as("SELECT role, banned FROM user WHERE id = ?")
            .bind(input.user_id)
            .fetch_optional(&state.pool)
            .await?;
    let (role, banned) =
        target.ok_or_else(|| ApiError::BadRequest("that account does not exist".into()))?;
    let role = Role::from_str(&role).map_err(|_| ApiError::Internal)?;
    if banned || !state.can(role, Permission::HandleTickets).await? {
        return Err(ApiError::BadRequest(
            "that account cannot handle reports".into(),
        ));
    }
    may_act(&state, &staff.0, id).await?;
    if store::by_id(&state.pool, id).await?.escalated_at.is_some()
        && !state.can(role, Permission::ManageSettings).await?
    {
        return Err(ApiError::BadRequest(
            "this report is with the admins: hand it to an admin".into(),
        ));
    }
    let force = state.can(staff.0.role, Permission::ManageSettings).await?;
    store::assign(&state.pool, state.now(), who, id, input.user_id, force).await?;
    staff_audit(
        &state,
        &staff.0,
        "ticket_assign",
        id,
        &format!("to user {}", input.user_id),
    )
    .await?;
    if input.user_id != who {
        let spec = NoticeSpec::new("ticket_player_reply", Severity::Info)
            .link(inbox_link(id))
            .dedupe(format!("ticket_player_reply:{id}"))
            .persist(false);
        notify(&state, Recipients::User(input.user_id), spec).await;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffMessageIn {
    body: String,
    #[serde(default)]
    internal: bool,
}

/// Tells the player they have an answer. Replaces an unread answer notice about the same report.
async fn tell_player(state: &AppState, user_id: i64, id: i64, kind: &'static str) {
    let severity = if kind == "ticket_resolved" {
        Severity::Success
    } else {
        Severity::Info
    };
    let spec = NoticeSpec::new(kind, severity)
        .link(help_link(id))
        .dedupe(format!("ticket:{id}"))
        .persist(false);
    notify(state, Recipients::User(user_id), spec).await;
}

pub async fn staff_reply(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<StaffMessageIn>,
) -> Result<Json<Value>, ApiError> {
    may_act(&state, &staff.0, id).await?;
    let body = store::clean(&input.body, store::BODY_MAX, "the message", true)?;
    let row = store::staff_message(
        &state.pool,
        state.now(),
        staff.0.user_id,
        id,
        &body,
        input.internal,
    )
    .await?;
    if !input.internal {
        tell_player(&state, row.user_id, id, "ticket_reply").await;
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveIn {
    #[serde(default)]
    note: String,
}

fn note(raw: &str) -> Result<String, ApiError> {
    if raw.trim().is_empty() {
        Ok(String::new())
    } else {
        store::clean(raw, store::NOTE_MAX, "the note", false)
    }
}

pub async fn resolve(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<ResolveIn>,
) -> Result<Json<Value>, ApiError> {
    may_act(&state, &staff.0, id).await?;
    let note = note(&input.note)?;
    let row = store::resolve(
        &state.pool,
        state.now(),
        id,
        Resolver::Staff(staff.0.user_id),
        &note,
    )
    .await?;
    staff_audit(&state, &staff.0, "ticket_resolve", id, &note).await?;
    tell_player(&state, row.user_id, id, "ticket_resolved").await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn staff_reopen(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    may_act(&state, &staff.0, id).await?;
    store::reopen(&state.pool, state.now(), id, None, staff.0.user_id).await?;
    staff_audit(&state, &staff.0, "ticket_reopen", id, "").await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EscalateIn {
    #[serde(default)]
    note: String,
}

/// A referee or monitor forwards a report they cannot resolve. It leaves their hands, waits for the
/// admins, and every admin is told.
pub async fn escalate(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<EscalateIn>,
) -> Result<Json<Value>, ApiError> {
    if is_admin(&state, &staff.0).await? {
        return Err(ApiError::BadRequest(
            "admins handle every report: there is no one above you to forward it to".into(),
        ));
    }
    let note = note(&input.note)?;
    store::escalate(&state.pool, state.now(), staff.0.user_id, id, &note).await?;
    staff_audit(&state, &staff.0, "ticket_escalate", id, &note).await?;
    let spec = NoticeSpec::new("ticket_escalated", Severity::Warning)
        .link(inbox_link(id))
        .dedupe("ticket_escalated")
        .persist(false);
    notify(
        &state,
        Recipients::Permission(Permission::ManageSettings),
        spec,
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BulkIn {
    ids: Vec<i64>,
    action: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    note: String,
}

/// One answer or one resolution for several reports, for a problem many players share. Each
/// report is handled on its own: one that is already resolved is skipped, not an error.
pub async fn bulk(
    staff: Staff<needs::HandleTickets>,
    State(state): State<AppState>,
    Json(input): Json<BulkIn>,
) -> Result<Json<Value>, ApiError> {
    let ids: Vec<i64> = {
        let mut seen = HashSet::new();
        input.ids.into_iter().filter(|i| seen.insert(*i)).collect()
    };
    if ids.is_empty() || ids.len() > store::BULK_MAX {
        return Err(ApiError::BadRequest(format!(
            "choose between 1 and {} reports",
            store::BULK_MAX
        )));
    }
    let reply = match input.action.as_str() {
        "reply" => Some(store::clean(
            &input.body,
            store::BODY_MAX,
            "the message",
            true,
        )?),
        "resolve" => None,
        _ => {
            return Err(ApiError::BadRequest(
                "the action is reply or resolve".into(),
            ));
        }
    };
    let note = note(&input.note)?;
    let admin = is_admin(&state, &staff.0).await?;
    let (mut done, mut skipped) = (0_u32, 0_u32);
    for id in ids {
        // Reports forwarded to the admins are skipped for anyone else.
        if !admin
            && store::by_id(&state.pool, id)
                .await
                .is_ok_and(|r| r.escalated_at.is_some())
        {
            skipped += 1;
            continue;
        }
        let result = match &reply {
            Some(body) => {
                store::staff_message(&state.pool, state.now(), staff.0.user_id, id, body, false)
                    .await
            }
            None => {
                store::resolve(
                    &state.pool,
                    state.now(),
                    id,
                    Resolver::Staff(staff.0.user_id),
                    &note,
                )
                .await
            }
        };
        match result {
            Ok(row) => {
                done += 1;
                let kind = if reply.is_some() {
                    "ticket_reply"
                } else {
                    "ticket_resolved"
                };
                tell_player(&state, row.user_id, id, kind).await;
            }
            Err(ApiError::Conflict(_) | ApiError::NotFound) => skipped += 1,
            Err(e) => return Err(e),
        }
    }
    staff_audit(
        &state,
        &staff.0,
        "ticket_bulk",
        0,
        &format!("{} on {done} reports, {skipped} skipped", input.action),
    )
    .await?;
    Ok(Json(json!({ "done": done, "skipped": skipped })))
}
