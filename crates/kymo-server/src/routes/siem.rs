//! How a SIEM reads the platform's monitor: the event feed it polls with its own read only
//! token, and the console's view of the feed, the token and the JSON file.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Require, needs};
use crate::error::ApiError;
use crate::monitor_store;
use crate::siem::{self, Cursor, FileSink, RequestMode};
use crate::state::AppState;

const MAX_LIMIT: i64 = siem::BATCH;

#[derive(Deserialize)]
pub struct FeedQuery {
    /// The `next` of the previous page; left out, the feed starts at the oldest event kept.
    #[serde(default)]
    after: String,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    requests: Option<String>,
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
}

/// The monitor's events as ECS documents, oldest first, for a SIEM to poll. Only the SIEM
/// token opens it, and it opens nothing else.
pub async fn feed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FeedQuery>,
) -> Result<Json<Value>, ApiError> {
    let allowed = match bearer(&headers) {
        Some(secret) => siem::token_matches(&state.pool, secret).await?,
        None => false,
    };
    if !allowed {
        return Err(ApiError::Unauthorized);
    }
    let from = Cursor::parse(&q.after).ok_or_else(|| {
        ApiError::BadRequest("after is the next value of the previous page".into())
    })?;
    let limit = q.limit.unwrap_or(MAX_LIMIT).clamp(1, MAX_LIMIT);
    let requests = match q.requests.as_deref() {
        None => RequestMode::default(),
        Some(raw) => RequestMode::parse(raw)
            .ok_or_else(|| ApiError::BadRequest("requests is off, errors or all".into()))?,
    };
    let (docs, next) = siem::page(&state.pool, state.now(), from, limit, requests).await?;
    // A full page from any table means there is more right away.
    let more = docs.len() as i64 >= limit;
    Ok(Json(json!({
        "events": docs.into_iter().map(|d| d.body).collect::<Vec<_>>(),
        "next": next.to_string(),
        "more": more,
    })))
}

/// The console's view: the token, the JSON file and how its writer is doing.
pub async fn overview(
    _: Require<needs::ManageSettings>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let file = FileSink::from_env().ok().flatten();
    Ok(Json(json!({
        "token_created_at": siem::token_created_at(&state.pool).await?,
        "file": file.as_ref().map(|f| json!({
            "path": f.path.display().to_string(),
            "requests": f.requests,
            "max_mb": f.max_bytes / (1024 * 1024),
        })),
        "status": siem::status(&state.pool).await?,
        "backlog": match &file {
            Some(f) => siem::backlog(&state.pool, state.now(), f.requests).await?,
            None => Value::Null,
        },
    })))
}

/// The last events as the SIEM receives them, so an organizer sees what is shared.
pub async fn preview(
    _: Require<needs::Monitor>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let from = siem::tail(&state.pool, state.now(), 10).await?;
    let (docs, _) = siem::page(&state.pool, state.now(), from, 10, RequestMode::Errors).await?;
    let events: Vec<Value> = docs.into_iter().rev().take(20).map(|d| d.body).collect();
    Ok(Json(json!({ "events": events })))
}

/// Makes the SIEM's token (replacing any older one) and shows it once.
pub async fn issue_token(
    who: Require<needs::ManageSettings>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let token = siem::issue_token(&state.pool, state.now()).await?;
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "siem_token_issued",
        "settings",
        "siem",
        "",
    )
    .await?;
    Ok(Json(json!({ "token": token })))
}

pub async fn revoke_token(
    who: Require<needs::ManageSettings>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    siem::revoke_token(&state.pool).await?;
    monitor_store::audit(
        &state.pool,
        state.now(),
        Some(&who.0),
        "siem_token_revoked",
        "settings",
        "siem",
        "",
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// Writes one test event to the JSON file now, to check the SIEM picks the file up.
pub async fn test_file(
    _: Require<needs::ManageSettings>,
    State(state): State<AppState>,
) -> Result<Json<Value>, ApiError> {
    let Some(sink) = FileSink::from_env().map_err(ApiError::BadRequest)? else {
        return Err(ApiError::BadRequest(format!(
            "no file is set: the operator sets {} on the server",
            siem::FILE_ENV
        )));
    };
    let tag = crate::run_tag::tag(&state.pool).await?;
    let doc = siem::test_doc(&tag, state.now());
    siem::append(&sink, &[doc])
        .await
        .map_err(ApiError::Conflict)?;
    Ok(Json(
        json!({ "ok": true, "path": sink.path.display().to_string() }),
    ))
}
