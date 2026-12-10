pub(crate) mod admin;
mod admin_challenges;
mod challenges;
mod code;
mod duel;
mod events;
mod instances;
mod integrity;
mod labs;
mod monitor;
mod notices;
mod ops;
mod organizer;
mod permissions;
mod players;
mod public;
mod rounds;
mod scoreboard;
mod siem;
mod site;
mod teams;
mod tickets;
mod vpn;

use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderName, HeaderValue};
use axum::middleware;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post, put};
use tower_http::trace::TraceLayer;

use crate::error::ApiError;
use crate::state::AppState;

/// The most a player's ordinary request may carry: a flag, a sign in, a team name, a profile edit.
/// Nothing a player sends there comes near it, and a body past it is refused before it is read.
/// Code submissions have their own, larger limit; the organizers' uploads and imports keep theirs.
pub const PLAYER_BODY_LIMIT: usize = 16 * 1024;
/// A code submission is at most 64 KB of source; escaped inside JSON it can take twice that.
const CODE_BODY_LIMIT: usize = 160 * 1024;
/// How long a flag, a sign in or a hint may take before the player is told the server is busy.
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// A route whose body is small.
fn small<S>(route: MethodRouter<S>) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    route.layer(DefaultBodyLimit::max(PLAYER_BODY_LIMIT))
}

/// A small route that also answers within `ANSWER_WITHIN`, or says the server is busy. The work is
/// not cancelled when the time is up: it finishes in the background, so a flag that was being
/// counted is still counted and the player is only told to look before trying again.
fn answered<S>(route: MethodRouter<S>) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    small(route).layer(middleware::from_fn(within_limit))
}

async fn within_limit(req: Request, next: Next) -> Response {
    let work = tokio::spawn(next.run(req));
    match tokio::time::timeout(ANSWER_WITHIN, work).await {
        Ok(Ok(response)) => response,
        Ok(Err(_)) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        Err(_) => {
            tracing::warn!("a request took longer than {ANSWER_WITHIN:?}; it keeps running");
            ApiError::Unavailable(
                "the server is busy and did not answer in time. What you sent may still be counted: look at the page before sending it again".into(),
            )
            .into_response()
        }
    }
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/auth/login", answered(post(public::login)))
        .route("/auth/logout", small(post(public::logout)))
        .route("/auth/me", get(public::me))
        .route("/registration", get(players::registration_status))
        .route("/auth/register", answered(post(players::register)))
        .route("/auth/player-login", answered(post(players::player_login)))
        .route("/admin/auth/login", answered(post(organizer::login)))
        .route("/me", small(get(players::me).put(players::update_me)))
        .route("/me/notices", get(notices::list))
        .route("/me/notices/unread-count", get(notices::unread_count))
        .route("/me/notices/stream", get(notices::stream))
        .route("/me/notices/read-all", post(notices::read_all))
        .route("/me/notices/{id}/read", post(notices::read))
        .route("/me/notices/{id}", delete(notices::dismiss))
        .route("/me/banners", get(notices::banners))
        .route("/tickets", answered(post(tickets::create)))
        .route("/tickets/mine", get(tickets::mine))
        .route("/tickets/unread", get(tickets::unread))
        .route("/tickets/{id}", get(tickets::show))
        .route("/tickets/{id}/messages", answered(post(tickets::reply)))
        .route("/tickets/{id}/resolve", small(post(tickets::close)))
        .route("/tickets/{id}/reopen", small(post(tickets::reopen)))
        .route("/admin/tickets", get(tickets::inbox))
        .route("/admin/tickets/summary", get(tickets::summary))
        .route("/admin/tickets/groups", get(tickets::groups))
        .route("/admin/tickets/bulk", small(post(tickets::bulk)))
        .route("/admin/tickets/{id}", get(tickets::staff_show))
        .route("/admin/tickets/{id}/take", small(post(tickets::take)))
        .route("/admin/tickets/{id}/release", small(post(tickets::release)))
        .route("/admin/tickets/{id}/assign", small(post(tickets::assign)))
        .route(
            "/admin/tickets/{id}/messages",
            small(post(tickets::staff_reply)),
        )
        .route("/admin/tickets/{id}/resolve", small(post(tickets::resolve)))
        .route(
            "/admin/tickets/{id}/escalate",
            small(post(tickets::escalate)),
        )
        .route(
            "/admin/tickets/{id}/reopen",
            small(post(tickets::staff_reopen)),
        )
        .route("/admin/events/{id}/notices", post(notices::announce))
        .route(
            "/admin/broadcasts",
            get(notices::broadcasts).post(notices::broadcast),
        )
        .route("/admin/broadcasts/{id}", delete(notices::withdraw))
        .route("/events", get(events::list))
        .route("/events/{slug}", get(events::show))
        .route(
            "/events/{slug}/register",
            small(post(events::register).delete(events::unregister)),
        )
        .route("/teams", small(post(teams::create)))
        .route("/teams/mine", get(teams::mine))
        .route("/teams/join", small(post(teams::join)))
        .route("/teams/{id}", get(teams::show))
        .route("/teams/{id}/leave", small(post(teams::leave)))
        .route(
            "/teams/{id}/invite-code/rotate",
            small(post(teams::rotate_code)),
        )
        .route("/teams/{id}/members/{user_id}", delete(teams::kick))
        .route(
            "/admin/events",
            get(events::admin_list).post(events::create),
        )
        .route(
            "/admin/events/{id}",
            put(events::update).delete(events::remove),
        )
        .route("/admin/events/{id}/state", post(events::set_state))
        .route(
            "/admin/events/{id}/registration",
            put(events::set_registration_closed),
        )
        .route(
            "/admin/events/{id}/participants",
            get(events::participants).post(events::add_participant),
        )
        .route(
            "/admin/events/{id}/participants/{participant_id}",
            delete(events::remove_participant),
        )
        .route("/admin/events/{id}/candidates", get(events::candidates))
        .route("/admin/events/{id}/integrity", get(integrity::list))
        .route(
            "/admin/events/{id}/code-matches",
            get(integrity::code_matches),
        )
        .route("/admin/code-matches/{id}", get(integrity::code_match))
        .route(
            "/admin/code-matches/{id}/dismiss",
            post(integrity::dismiss_code_match),
        )
        .route("/admin/referee/events", get(integrity::referee_events))
        .route(
            "/admin/referee/events/{id}/participants",
            get(integrity::referee_participants),
        )
        .route(
            "/admin/events/{id}/rounds",
            get(rounds::show).put(rounds::configure),
        )
        .route(
            "/admin/events/{id}/rounds/{number}/start",
            post(rounds::start),
        )
        .route("/admin/events/{id}/rounds/{number}/end", post(rounds::end))
        .route(
            "/admin/events/{id}/rounds/{number}/lock-below",
            post(rounds::lock_below),
        )
        .route(
            "/admin/events/{id}/rounds/unlock-all",
            post(rounds::unlock_all),
        )
        .route(
            "/admin/events/{id}/participants/{participant_id}/lock",
            post(rounds::lock_one).delete(rounds::unlock_one),
        )
        .route("/admin/events/{id}/disqualify", post(integrity::disqualify))
        .route(
            "/admin/events/{id}/participants/{participant_id}/disqualify",
            post(integrity::disqualify_participant).delete(integrity::reinstate_participant),
        )
        .route(
            "/admin/events/{id}/disqualify/{user_id}",
            delete(integrity::reinstate),
        )
        .route(
            "/admin/events/{id}/strikes/{user_id}",
            delete(integrity::forgive),
        )
        .route(
            "/admin/users",
            get(players::list_users).post(players::create_user),
        )
        .route(
            "/admin/users/{id}",
            put(players::update_user).delete(players::delete_user),
        )
        .route(
            "/admin/registration",
            get(players::get_registration).put(players::set_registration),
        )
        .route(
            "/admin/permissions",
            get(permissions::show).put(permissions::update),
        )
        .route("/admin/permissions/reset", post(permissions::reset))
        .route("/permissions/mine", get(permissions::mine))
        .route(
            "/admin/tournaments/{id}/challenge-settings",
            put(duel::save_settings),
        )
        .route(
            "/admin/tournaments/{id}/roster/from-registrations",
            post(duel::fill_roster),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/challenges",
            put(duel::assign),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/duel",
            get(duel::staff_view),
        )
        .route(
            "/admin/tournaments/{id}/rounds/start",
            post(duel::start_round),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/finalize",
            post(duel::finalize),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/restart",
            post(duel::restart),
        )
        .route("/tournaments/{slug}/play/mine", get(duel::mine))
        .route(
            "/tournaments/{slug}/matches/{match_id}/play",
            get(duel::play),
        )
        .route(
            "/tournaments/{slug}/matches/{match_id}/challenges/{challenge_id}/submit",
            post(duel::answer),
        )
        .route(
            "/admin/challenges/{id}/solvers",
            get(admin_challenges::solvers),
        )
        .route(
            "/admin/challenges/{id}/items",
            get(admin_challenges::list_items).put(admin_challenges::put_items),
        )
        .route(
            "/admin/contact",
            get(players::get_contact).put(players::set_contact),
        )
        .route("/events/{slug}/challenges", get(challenges::list))
        .route(
            "/events/{slug}/challenges/{id}/solvers",
            get(challenges::solvers),
        )
        .route(
            "/events/{slug}/challenges/{id}/submit",
            answered(post(challenges::submit)),
        )
        .route(
            "/events/{slug}/challenges/{id}/items/{item_id}/submit",
            answered(post(challenges::submit_item)),
        )
        .route(
            "/events/{slug}/challenges/{id}/hints/{hint_id}/unlock",
            answered(post(challenges::unlock_hint)),
        )
        .route(
            "/events/{slug}/challenges/{id}/code",
            post(code::run).layer(DefaultBodyLimit::max(CODE_BODY_LIMIT)),
        )
        .route("/admin/challenges/{id}/code", put(code::put_config))
        .route("/admin/challenges/{id}/code/test", post(code::test_run))
        .route(
            "/events/{slug}/challenges/{id}/attachments/{attachment_id}",
            get(challenges::download),
        )
        .route(
            "/events/{slug}/challenges/{id}/instance",
            small(
                get(instances::show)
                    .post(instances::start)
                    .delete(instances::stop),
            ),
        )
        .route(
            "/events/{slug}/challenges/{id}/instance/restart",
            small(post(instances::restart)),
        )
        .route("/events/{slug}/instances", get(instances::list))
        .route("/admin/events/{id}/instances", get(instances::admin_list))
        .route(
            "/admin/events/{id}/instances/stop",
            post(instances::admin_stop_many),
        )
        .route("/admin/instances/{id}", delete(instances::admin_stop))
        .route("/admin/instances/{id}/flags", get(instances::admin_flags))
        .route(
            "/admin/instances/{id}/verify-log",
            get(instances::admin_verify_log),
        )
        .route("/admin/instances/reap", post(instances::admin_reap))
        .route("/vpn", get(vpn::status))
        .route("/vpn/connection", get(vpn::connection))
        .route("/me/instance", get(instances::mine))
        .route("/vpn/profile", small(post(vpn::profile)))
        .route("/admin/labs", get(labs::list).post(labs::create))
        .route("/admin/labs/{id}", put(labs::update).delete(labs::delete))
        .route("/admin/labs/{id}/test", post(labs::test))
        .route("/admin/lab-choices", get(labs::choices))
        .route("/admin/lab-choices/{id}/artifacts", get(labs::artifacts))
        .route("/admin/labs/{id}/instances", get(labs::instances))
        .route("/admin/labs/{id}/reconcile", post(labs::reconcile))
        .route(
            "/admin/labs/{id}/instances/{name}/screen",
            get(labs::screen),
        )
        .route("/admin/events/{id}/lab", put(labs::set_event_lab))
        .route("/admin/challenges/{id}/lab", put(labs::set_challenge_lab))
        .route(
            "/admin/events/{id}/lab-hosts",
            get(labs::event_lab_hosts).put(labs::set_event_lab_hosts),
        )
        .route(
            "/admin/events/{id}/assignments/{scorer}",
            put(labs::set_assignment),
        )
        .route(
            "/admin/challenges/{id}/placement",
            put(labs::set_challenge_placement),
        )
        .route("/admin/monitor/labs", get(labs::monitor_list))
        .route("/admin/labs/{id}/health-history", get(labs::health_history))
        .route("/events/{slug}/lab-hosts", get(instances::lab_view))
        .route(
            "/events/{slug}/lab-host",
            small(post(instances::lab_switch)),
        )
        .route("/admin/vpn", get(vpn::admin_status))
        .route("/admin/vpn/sync", post(vpn::admin_sync))
        .route("/admin/vpn/clients/{user_id}", delete(vpn::admin_revoke))
        .route("/admin/events/{id}/network", put(vpn::set_network))
        .route("/admin/events/{id}/max-starts", put(events::set_max_starts))
        .route("/health", get(ops::live))
        .route("/admin/ops/health", get(ops::health))
        .route("/admin/ops/cleanup", post(ops::cleanup))
        .route("/siem/events", get(siem::feed))
        .route("/admin/siem", get(siem::overview))
        .route("/admin/siem/preview", get(siem::preview))
        .route(
            "/admin/siem/token",
            post(siem::issue_token).delete(siem::revoke_token),
        )
        .route("/admin/siem/test", post(siem::test_file))
        .route(
            "/admin/ops/backups",
            get(ops::list_backups).post(ops::create_backup),
        )
        .route("/admin/ops/backup/download", get(ops::download_backup))
        .route("/admin/events/{id}/export", get(ops::export_event))
        .route(
            "/admin/events/import",
            post(ops::import_event).layer(DefaultBodyLimit::max(ops::BUNDLE_BODY_LIMIT)),
        )
        .route("/admin/monitor/requests", get(monitor::requests))
        .route("/admin/monitor/summary", get(monitor::summary))
        .route(
            "/admin/monitor/events/{id}/submissions",
            get(monitor::submissions),
        )
        .route(
            "/admin/monitor/rules",
            get(monitor::list_rules).post(monitor::create_rule),
        )
        .route(
            "/admin/monitor/rules/{id}",
            put(monitor::update_rule).delete(monitor::delete_rule),
        )
        .route(
            "/admin/monitor/bans",
            get(monitor::list_bans).post(monitor::create_ban),
        )
        .route("/admin/monitor/bans/{id}", delete(monitor::lift_ban))
        .route("/admin/monitor/addresses/{ip}", get(monitor::address_use))
        .route("/admin/monitor/audit", get(monitor::audit))
        .route("/admin/monitor/series", get(monitor::series))
        .route("/admin/monitor/hot", get(monitor::hot))
        .route("/admin/monitor/heatmap", get(monitor::heatmap))
        .route("/admin/monitor/alerts", get(monitor::list_alerts))
        .route("/admin/monitor/alerts/{id}", get(monitor::alert_details))
        .route(
            "/admin/monitor/alerts/{id}/dismiss",
            post(monitor::dismiss_alert),
        )
        .route(
            "/admin/monitor/alerts/{id}/ban",
            post(monitor::ban_from_alert),
        )
        .route("/admin/monitor/detectors", get(monitor::list_detectors))
        .route(
            "/admin/monitor/detectors/{kind}",
            put(monitor::save_detector).delete(monitor::reset_detector),
        )
        .route("/events/{slug}/scoreboard", get(scoreboard::scoreboard))
        .route(
            "/events/{slug}/scoreboard/timeline",
            get(scoreboard::timeline),
        )
        .route("/events/{slug}/progress", get(scoreboard::progress))
        .route("/events/{slug}/stream", get(challenges::stream))
        .route("/teams/{id}/progress", get(scoreboard::team_progress))
        .route(
            "/admin/events/{id}/categories",
            get(admin_challenges::list_categories).post(admin_challenges::create_category),
        )
        .route(
            "/admin/categories/{id}",
            put(admin_challenges::update_category).delete(admin_challenges::delete_category),
        )
        .route(
            "/admin/events/{id}/challenges",
            get(admin_challenges::list_challenges).post(admin_challenges::create_challenge),
        )
        .route(
            "/admin/challenges/{id}",
            get(admin_challenges::show_challenge)
                .put(admin_challenges::update_challenge)
                .delete(admin_challenges::delete_challenge),
        )
        .route(
            "/admin/challenges/{id}/publish",
            post(admin_challenges::publish),
        )
        .route(
            "/admin/challenges/{id}/unpublish",
            post(admin_challenges::unpublish),
        )
        .route(
            "/admin/challenges/{id}/retire",
            post(admin_challenges::retire),
        )
        .route(
            "/admin/challenges/{id}/schedule",
            put(admin_challenges::schedule),
        )
        .route(
            "/admin/challenges/{id}/test",
            post(admin_challenges::test_flag),
        )
        .route(
            "/admin/challenges/{id}/hints",
            post(admin_challenges::create_hint),
        )
        .route(
            "/admin/hints/{id}",
            put(admin_challenges::update_hint).delete(admin_challenges::delete_hint),
        )
        .route(
            "/admin/challenges/{id}/attachments",
            post(admin_challenges::upload_attachment)
                .layer(DefaultBodyLimit::max(admin_challenges::UPLOAD_BODY_LIMIT)),
        )
        .route(
            "/admin/attachments/{id}/preview",
            get(admin_challenges::preview_attachment),
        )
        .route(
            "/admin/attachments/{id}",
            delete(admin_challenges::delete_attachment),
        )
        .route(
            "/admin/events/{id}/submissions",
            get(admin_challenges::submissions),
        )
        .route(
            "/admin/events/{id}/submissions/{sid}/value",
            get(admin_challenges::reveal_submission),
        )
        .route(
            "/admin/events/{id}/jeopardy",
            get(admin_challenges::get_settings).put(admin_challenges::put_settings),
        )
        .route(
            "/admin/events/{id}/scoreboard",
            post(admin_challenges::set_scoreboard),
        )
        .route("/ladder", get(public::ladder))
        .route("/ladder/timeline", get(public::ladder_timeline))
        .route(
            "/admin/events/{id}/scoreboard.csv",
            get(scoreboard::export_csv),
        )
        .route(
            "/report/{code}",
            get(public::report_info).post(public::report_submit),
        )
        .route("/tournaments", get(public::list).post(admin::create))
        .route("/tournaments/{slug}", get(public::show))
        .route("/tournaments/{slug}/events", get(public::events))
        .route("/tournaments/{slug}/activity", get(public::activity))
        .route("/tournaments/{slug}/calendar.ics", get(public::calendar))
        .route("/settings", get(public::appearance))
        .route("/home", get(site::home))
        .route("/admin/home", put(site::save_home).delete(site::reset_home))
        .route("/public/events/{slug}", get(site::public_event))
        .route("/public/scoreboards", get(site::public_scoreboards))
        .route("/events/{slug}/rules", get(site::rules))
        .route("/admin/events/{id}/rules", put(site::save_rules))
        .route("/admin/demo", post(admin::load_demo))
        .route("/admin/import", post(admin::import))
        .route(
            "/admin/settings",
            put(admin::save_appearance).delete(admin::reset_appearance),
        )
        .route(
            "/admin/tokens",
            get(admin::list_tokens).post(admin::create_token),
        )
        .route("/admin/tokens/{id}", delete(admin::revoke_token))
        .route(
            "/admin/webhooks",
            get(admin::list_webhooks).post(admin::create_webhook),
        )
        .route("/admin/webhooks/{id}", delete(admin::delete_webhook))
        .route("/admin/reports", get(admin::list_reports))
        .route("/admin/reports/{id}/approve", post(admin::approve_report))
        .route("/admin/reports/{id}/reject", post(admin::reject_report))
        .route(
            "/admin/tournaments/{id}/teams/{team}/code",
            post(admin::team_code),
        )
        .route("/admin/webhooks/{id}/test", post(admin::test_webhook))
        .route(
            "/admin/tournaments/{id}",
            put(admin::rename).delete(admin::remove),
        )
        .route("/admin/tournaments/{id}/teams", put(admin::set_teams))
        .route("/admin/tournaments/{id}/start", post(admin::start))
        .route("/admin/tournaments/{id}/reset", post(admin::reset))
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/result",
            put(admin::set_result),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/result",
            delete(admin::clear_result),
        )
        .route("/admin/tournaments/{id}/tiebreak", put(admin::set_tiebreak))
        .route("/admin/tournaments/{id}/accent", put(admin::set_accent))
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/schedule",
            put(admin::set_schedule),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/games",
            put(admin::set_games),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/live",
            put(admin::set_live),
        )
        .route(
            "/admin/tournaments/{id}/matches/{match_id}/forfeit",
            put(admin::set_forfeit),
        );
    Router::new()
        // Liveness for load balancers and the image healthcheck, outside the sign in gate and the
        // address bans so a probe is never locked out. The same answer as /api/v1/health.
        .route("/health", get(ops::live))
        // The local certificate authority, for players to install (404 unless KYMO_TLS=local).
        .route(
            "/ca.crt",
            get(|State(state): State<AppState>| async move {
                crate::tls::ca_response(state.https().and_then(|h| h.ca_pem.as_deref()))
            }),
        )
        .nest(
            "/api/v1",
            api.fallback(not_found)
                .layer(middleware::from_fn_with_state(
                    state.clone(),
                    crate::gate::require_login,
                ))
                .layer(middleware::from_fn_with_state(
                    state.clone(),
                    crate::monitor::layer,
                ))
                .layer(middleware::map_response(json_errors)),
        )
        .fallback(crate::assets::serve)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security_headers,
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn not_found() -> ApiError {
    ApiError::NotFound
}

/// Framework rejections (bad JSON, wrong method, oversized body) come back as plain text or
/// empty bodies. Replace them with the API's JSON envelope and a generic message, so clients
/// get one error shape and no parser internals.
async fn json_errors(response: Response<Body>) -> Response<Body> {
    let status = response.status();
    let is_error = status.is_client_error() || status.is_server_error();
    let is_json = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if !is_error || is_json {
        return response;
    }
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        tracing::warn!("refused a request body over the size limit");
    }
    let message = match status {
        StatusCode::METHOD_NOT_ALLOWED => "method not allowed".to_string(),
        StatusCode::PAYLOAD_TOO_LARGE => "request body is too large".to_string(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "send the body as application/json".to_string(),
        StatusCode::NOT_FOUND => "not found".to_string(),
        s if s.is_server_error() => "internal error".to_string(),
        // A JSON body of the wrong shape: axum's text names the field and the expected type.
        StatusCode::UNPROCESSABLE_ENTITY => {
            let text = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            json_problem(&text)
        }
        _ => "invalid request".to_string(),
    };
    (status, axum::Json(serde_json::json!({ "error": message }))).into_response()
}

/// "invalid request: flag: invalid type: integer `5`, expected a string" from axum's rejection
/// text, without its preamble and its line and column.
fn json_problem(text: &str) -> String {
    let detail = text
        .split_once("target type: ")
        .map_or(text, |(_, rest)| rest)
        .trim();
    let detail = match detail.rfind(" at line ") {
        Some(i) => &detail[..i],
        None => detail,
    };
    if detail.is_empty() || detail.len() > 300 {
        "invalid request".to_string()
    } else {
        format!("invalid request: {detail}")
    }
}

const CSP_BASE: &str =
    "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:";

/// Everything is denied framing except the embed pages, whose whole purpose is to sit in an
/// iframe on someone else's site or a stream overlay.
async fn security_headers(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let embeddable = request.uri().path().starts_with("/embed/");
    let mut response = next.run(request).await;
    let hsts = state.https().is_some_and(|h| h.hsts);
    let headers = response.headers_mut();
    let mut set = |name: &'static str, value: String| {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers
                .entry(HeaderName::from_static(name))
                .or_insert(value);
        }
    };
    set("x-content-type-options", "nosniff".into());
    set("referrer-policy", "same-origin".into());
    if hsts {
        set("strict-transport-security", "max-age=31536000".into());
    }
    if embeddable {
        set(
            "content-security-policy",
            format!("{CSP_BASE}; frame-ancestors *"),
        );
    } else {
        set("x-frame-options", "DENY".into());
        set(
            "content-security-policy",
            format!("{CSP_BASE}; frame-ancestors 'none'"),
        );
    }
    response
}
