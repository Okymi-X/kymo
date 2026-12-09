//! Portable backup of one Jeopardy event: its settings, categories, challenges with flags,
//! hints and attachments, rounds and how instances are placed on lab hosts. Lab hosts belong to
//! one server, so a bundle names none and imports with the event's single host. Players, teams,
//! solves and submissions are not included; the full database snapshot covers those. A bundle
//! holds flags, so only people who may manage challenges can export or import one.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kymo_core::{EventKind, Mode};
use kymo_jeopardy::{FlagSpec, Scoring};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use crate::challenge_store::{self as store, ChallengeFields, FlagInput, FlagSet};
use crate::error::ApiError;
use crate::event_store::{self, EventFields, EventRow, MAX_NAME};
use crate::jeopardy_store::{self, JeopardySettings};
use crate::text::{clean_name, slugify};

pub const FORMAT: &str = "kymo-event";
pub const VERSION: u32 = 1;
const MAX_CATEGORIES: usize = 50;
const MAX_CHALLENGES: usize = 500;
const MAX_HINTS: usize = 20;
const MAX_ATTACHMENTS: usize = 20;
const MAX_ATTACHMENT: usize = 10 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    pub exported_at: i64,
    pub event: EventPart,
    pub settings: JeopardySettings,
    pub categories: Vec<CategoryPart>,
    pub challenges: Vec<ChallengePart>,
    /// Older bundles have none: the event imports without rounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<RoundsPart>,
    /// Older bundles have none: the event imports with the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lab: Option<LabPart>,
}

#[derive(Serialize, Deserialize)]
pub struct RoundsPart {
    pub enabled: bool,
    pub lock_late: bool,
    pub rounds: Vec<RoundPart>,
}

#[derive(Serialize, Deserialize)]
pub struct RoundPart {
    pub name: String,
    pub minutes: i64,
    pub scheduled_at: Option<i64>,
    pub keep_top: Option<i64>,
    pub min_flags: Option<i64>,
}

/// The placement settings without the hosts. `placement` is kept for the reader: an import
/// always starts as `single`, since the hosts of a pool exist only on the server they came from.
#[derive(Serialize, Deserialize)]
pub struct LabPart {
    pub placement: String,
    pub fill_threshold_pct: i64,
    pub instance_mode: String,
    pub host_switching: bool,
    pub expected_instances_per_player: i64,
    pub stop_on_solve: bool,
}

fn published() -> String {
    "published".into()
}

#[derive(Serialize, Deserialize)]
pub struct EventPart {
    pub name: String,
    pub description: String,
    pub mode: String,
    pub team_min: i64,
    pub team_max: i64,
    pub allow_invites: bool,
    pub roster_locked: bool,
    pub scoreboard_public: bool,
    /// Older bundles have no network mode and import as published.
    #[serde(default = "published")]
    pub network_mode: String,
    pub registration_opens: Option<i64>,
    pub registration_closes: Option<i64>,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
    /// Older bundles have none: a closing time then meant "closes at that time".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration_policy: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct CategoryPart {
    pub name: String,
    pub position: i64,
}

#[derive(Serialize, Deserialize)]
pub struct HintPart {
    pub content: String,
    pub cost: i64,
    pub position: i64,
}

#[derive(Serialize, Deserialize)]
pub struct AttachmentPart {
    pub name: String,
    pub mime: String,
    pub sha256: String,
    pub data_base64: String,
    /// A text file filled in with each downloader's own flag. Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub template: bool,
}

fn flag_kind() -> String {
    "flag".into()
}

#[derive(Serialize, Deserialize)]
pub struct ItemPart {
    pub question: String,
    pub answer: FlagSpec,
    pub case_sensitive: bool,
    pub points: i64,
    pub max_attempts: Option<i64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub answer_format: String,
}

#[derive(Serialize, Deserialize)]
pub struct ChallengePart {
    pub category: String,
    pub title: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    pub scoring: Scoring,
    pub flag: FlagSpec,
    pub flag_prefix: String,
    pub flag_suffix: String,
    pub case_sensitive: bool,
    pub max_attempts: Option<i64>,
    /// Starts plus restarts a player gets on this challenge's instance; none follows the event's default.
    #[serde(default)]
    pub max_starts: Option<i64>,
    pub state: String,
    pub release_at: Option<i64>,
    pub retire_at: Option<i64>,
    pub position: i64,
    pub requires_instance: bool,
    pub instance_config: Option<Value>,
    /// `flag` (also instance backed) or `dfir`. Older bundles have only flag challenges.
    #[serde(default = "flag_kind")]
    pub kind: String,
    /// The questions of a DFIR challenge.
    #[serde(default)]
    pub items: Vec<ItemPart>,
    /// `dynamic` when the flags are generated for every run. Written only when it is not static.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag_mode: Option<String>,
    /// A Responder challenge. Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub responder: bool,
    /// The flags of a dynamic or multi flag challenge. Generated run flags are never exported.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<FlagInput>,
    pub hints: Vec<HintPart>,
    pub attachments: Vec<AttachmentPart>,
    /// A coding challenge's languages, tests and limits. Written only for a coding challenge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<crate::code::CodeConfig>,
    /// The title of the challenge in this bundle that must be solved before this one opens.
    /// Written only when set; the title must name exactly one challenge of the bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    /// A tag the lab host must have to run it. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_tag: Option<String>,
    /// A shared event may share its instance. Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shareable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_users_per_instance: Option<i64>,
}

fn bad(message: impl Into<String>) -> ApiError {
    ApiError::BadRequest(message.into())
}

pub async fn export(pool: &SqlitePool, event: &EventRow, now: i64) -> Result<Bundle, ApiError> {
    if event.kind != "jeopardy" {
        return Err(ApiError::Conflict(
            "only Jeopardy events have a bundle, tournaments use the tournament backup".into(),
        ));
    }
    let categories = store::categories(pool, event.id).await?;
    let names: HashMap<i64, String> = categories.iter().map(|c| (c.id, c.name.clone())).collect();
    let mut hints = HashMap::<i64, Vec<HintPart>>::new();
    for h in store::hints_of_event(pool, event.id).await? {
        hints.entry(h.challenge_id).or_default().push(HintPart {
            content: h.content,
            cost: h.cost,
            position: h.position,
        });
    }
    let rows = store::challenges(pool, event.id).await?;
    let titles: HashMap<i64, String> = rows.iter().map(|r| (r.id, r.title.clone())).collect();
    let mut challenges = Vec::new();
    for row in rows {
        let mut attachments = Vec::new();
        for meta in store::attachments_of_challenge(pool, row.id).await? {
            let data = store::attachment_data(pool, meta.id).await?;
            attachments.push(AttachmentPart {
                name: meta.name,
                mime: meta.mime,
                sha256: meta.sha256,
                data_base64: STANDARD.encode(data),
                template: meta.template,
            });
        }
        let fields = ChallengeFields::from(&row);
        let set = FlagSet::from_rows(&row, &store::flag_rows(pool, row.id).await?);
        challenges.push(ChallengePart {
            flag_mode: (set.mode != "static").then(|| set.mode.clone()),
            responder: set.responder,
            flags: if set.uses_rows() {
                set.flags
            } else {
                Vec::new()
            },
            category: names.get(&row.category_id).cloned().unwrap_or_default(),
            title: fields.title,
            description: fields.description,
            author: fields.author,
            scoring: fields.scoring,
            flag: fields.flag,
            flag_prefix: fields.flag_prefix,
            flag_suffix: fields.flag_suffix,
            case_sensitive: fields.case_sensitive,
            max_attempts: fields.max_attempts,
            max_starts: fields.max_starts,
            state: row.state.clone(),
            release_at: fields.release_at,
            retire_at: fields.retire_at,
            position: fields.position,
            requires_instance: fields.requires_instance,
            instance_config: fields.instance_config,
            kind: row.kind.clone(),
            code: crate::code::config_of(pool, row.id).await?,
            items: crate::duel_store::items(pool, row.id)
                .await?
                .into_iter()
                .map(|i| ItemPart {
                    question: i.question,
                    answer: i.answer,
                    case_sensitive: i.case_sensitive,
                    points: i.points,
                    max_attempts: i.max_attempts,
                    answer_format: i.answer_format,
                })
                .collect(),
            hints: hints.remove(&row.id).unwrap_or_default(),
            attachments,
            requires: row
                .requires_challenge_id
                .and_then(|id| titles.get(&id).cloned()),
            requires_tag: row.requires_tag.clone(),
            shareable: row.shareable,
            max_users_per_instance: row.max_users_per_instance,
        });
    }
    Ok(Bundle {
        format: FORMAT.into(),
        version: VERSION,
        exported_at: now,
        event: EventPart {
            name: event.name.clone(),
            description: event.description.clone(),
            mode: event.mode.clone(),
            team_min: event.team_min,
            team_max: event.team_max,
            allow_invites: event.allow_invites,
            roster_locked: event.roster_locked,
            scoreboard_public: event.scoreboard_public,
            network_mode: event.network_mode.clone(),
            registration_opens: event.registration_opens,
            registration_closes: event.registration_closes,
            registration_policy: Some(event.registration_policy.clone()),
            starts_at: event.starts_at,
            ends_at: event.ends_at,
        },
        settings: jeopardy_store::settings(pool, event.id).await?,
        categories: categories
            .into_iter()
            .map(|c| CategoryPart {
                name: c.name,
                position: c.position,
            })
            .collect(),
        challenges,
        rounds: Some(RoundsPart {
            enabled: crate::rounds::enabled(pool, event.id).await?,
            lock_late: crate::rounds::lock_late_enabled(pool, event.id).await?,
            rounds: crate::rounds::list(pool, event.id)
                .await?
                .into_iter()
                .map(|r| RoundPart {
                    name: r.name,
                    minutes: r.minutes,
                    scheduled_at: r.scheduled_at,
                    keep_top: r.keep_top,
                    min_flags: r.min_flags,
                })
                .collect(),
        }),
        lab: Some(LabPart {
            placement: event.placement.clone(),
            fill_threshold_pct: event.fill_threshold_pct,
            instance_mode: event.instance_mode.clone(),
            host_switching: event.host_switching,
            expected_instances_per_player: event.expected_instances_per_player,
            stop_on_solve: event.stop_on_solve,
        }),
    })
}

#[derive(Default, Clone, Copy)]
pub struct ImportOptions {
    /// Keep the registration, start and end times. Off, the new event has no schedule.
    pub keep_times: bool,
    /// Keep published and retired challenges as they were. Off, everything imports as a
    /// draft to be reviewed and published by hand.
    pub keep_state: bool,
    /// Whether this server has a VPN. Without one, a VPN event imports as published.
    pub vpn_available: bool,
}

/// A challenge ready to write: everything decoded and checked before the first insert.
struct Prepared {
    flag_set: FlagSet,
    fields: ChallengeFields,
    category: String,
    state: String,
    hints: Vec<(String, i64, i64)>,
    attachments: Vec<(String, String, Vec<u8>, bool)>,
    items: Vec<crate::duel_store::ItemFields>,
    code: Option<crate::code::CodeConfig>,
    /// The title of the parent challenge, resolved to an id once every challenge is written.
    requires: Option<String>,
    requires_tag: Option<String>,
    shareable: bool,
    max_users_per_instance: Option<i64>,
}

fn prepare(bundle: &Bundle) -> Result<(EventFields, Vec<Prepared>), ApiError> {
    if bundle.format != FORMAT || bundle.version != VERSION {
        return Err(bad(format!(
            "this is not a {FORMAT} bundle of version {VERSION}"
        )));
    }
    if bundle.categories.len() > MAX_CATEGORIES || bundle.challenges.len() > MAX_CHALLENGES {
        return Err(bad("the bundle has too many categories or challenges"));
    }
    let name = clean_name(&bundle.event.name, MAX_NAME)?;
    let mode = Mode::from_str(&bundle.event.mode).map_err(|_| bad("unknown event mode"))?;
    let fields = EventFields {
        kind: EventKind::Jeopardy,
        mode,
        name,
        description: bundle.event.description.trim().to_owned(),
        registration_opens: bundle.event.registration_opens,
        registration_closes: bundle.event.registration_closes,
        starts_at: bundle.event.starts_at,
        ends_at: bundle.event.ends_at,
        scoreboard_public: bundle.event.scoreboard_public,
        team_min: bundle.event.team_min,
        team_max: bundle.event.team_max,
        allow_invites: bundle.event.allow_invites,
        roster_locked: bundle.event.roster_locked,
        // Bundles from before registration policies: a closing time meant "at that time".
        registration_policy: match bundle.event.registration_policy.as_deref() {
            Some(text) => kymo_core::RegistrationPolicy::parse(text)
                .ok_or_else(|| bad("the bundle's registration policy is unknown"))?,
            None if bundle.event.registration_closes.is_some() => {
                kymo_core::RegistrationPolicy::AtTime
            }
            None => kymo_core::RegistrationPolicy::AtStart,
        },
    };
    bundle.settings.validate()?;
    if let Some(lab) = &bundle.lab
        && (!event_store::INSTANCE_MODES.contains(&lab.instance_mode.as_str())
            || !(1..=100).contains(&lab.fill_threshold_pct)
            || !(1..=20).contains(&lab.expected_instances_per_player))
    {
        return Err(bad("the bundle's lab settings are not valid"));
    }

    let mut seen = HashSet::new();
    for c in &bundle.categories {
        if c.name.trim().is_empty() || c.name.chars().count() > 60 || !seen.insert(c.name.clone()) {
            return Err(bad("category names are unique, 1 to 60 characters"));
        }
    }
    let mut prepared = Vec::new();
    for part in &bundle.challenges {
        if !seen.contains(&part.category) {
            return Err(bad(format!(
                "challenge {:?} uses an unknown category",
                part.title
            )));
        }
        if !matches!(part.state.as_str(), "draft" | "published" | "retired") {
            return Err(bad("a challenge state is draft, published or retired"));
        }
        let fields = ChallengeFields {
            category_id: 0,
            title: part.title.clone(),
            description: part.description.clone(),
            author: part.author.clone(),
            scoring: part.scoring,
            flag: part.flag.clone(),
            flag_prefix: part.flag_prefix.clone(),
            flag_suffix: part.flag_suffix.clone(),
            case_sensitive: part.case_sensitive,
            max_attempts: part.max_attempts,
            max_starts: part.max_starts,
            release_at: part.release_at,
            retire_at: part.retire_at,
            position: part.position,
            requires_instance: part.requires_instance,
            instance_config: part.instance_config.clone(),
            kind: part.kind.clone(),
            requires_challenge_id: None,
        };
        if let Some(parent) = &part.requires {
            let named = bundle
                .challenges
                .iter()
                .filter(|c| c.title == *parent)
                .count();
            if named != 1 || *parent == part.title {
                return Err(bad(format!(
                    "challenge {:?} requires {parent:?}, which must name exactly one other challenge of the bundle",
                    part.title
                )));
            }
        }
        if !matches!(part.kind.as_str(), "flag" | "dfir" | "code") {
            return Err(bad("a challenge type is flag, dfir or code"));
        }
        if part.kind == "code" {
            let Some(code) = &part.code else {
                return Err(bad("a coding challenge needs its languages and tests"));
            };
            code.validate()?;
            if part.requires_instance {
                return Err(bad("a coding challenge starts no instance"));
            }
        }
        if part.kind == "dfir" {
            if !matches!(part.scoring, Scoring::Static { .. }) || part.requires_instance {
                return Err(bad("a DFIR challenge has fixed points and no instance"));
            }
            let points: Vec<u32> = part
                .items
                .iter()
                .map(|i| u32::try_from(i.points).unwrap_or(0))
                .collect();
            let total = u32::try_from(kymo_jeopardy::current_value(&part.scoring, 0)).unwrap_or(0);
            kymo_duel::check_items(total, &points)
                .map_err(|e| bad(format!("{}: {e}", part.title)))?;
            for i in &part.items {
                i.answer.validate().map_err(|e| bad(e.to_string()))?;
            }
        }
        fields.validate()?;
        let flag_set = FlagSet {
            mode: part.flag_mode.clone().unwrap_or_else(|| "static".into()),
            responder: part.responder,
            flags: part.flags.clone(),
        };
        flag_set.validate(&fields, false)?;
        if part.hints.len() > MAX_HINTS || part.attachments.len() > MAX_ATTACHMENTS {
            return Err(bad("a challenge has at most 20 hints and 20 attachments"));
        }
        let mut hints = Vec::new();
        for h in &part.hints {
            hints.push((store::check_hint(&h.content, h.cost)?, h.cost, h.position));
        }
        let mut attachments = Vec::new();
        for a in &part.attachments {
            let data = STANDARD
                .decode(a.data_base64.trim())
                .map_err(|_| bad("an attachment is not valid base64"))?;
            if data.is_empty() || data.len() > MAX_ATTACHMENT {
                return Err(bad("attachments are 1 byte to 10 MB"));
            }
            let digest: String = Sha256::digest(&data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if !a.sha256.eq_ignore_ascii_case(&digest) {
                return Err(bad(format!(
                    "attachment {:?} does not match its checksum",
                    a.name
                )));
            }
            attachments.push((
                store::clean_filename(&a.name),
                store::clean_mime(&a.mime),
                data,
                a.template,
            ));
        }
        let requires_tag = match part.requires_tag.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(t) => Some(crate::lab_store::check_tag(t)?),
        };
        if part
            .max_users_per_instance
            .is_some_and(|n| !(1..=10_000).contains(&n))
        {
            return Err(bad("the users per instance are 1 to 10000"));
        }
        prepared.push(Prepared {
            requires_tag,
            shareable: part.shareable,
            max_users_per_instance: part.max_users_per_instance,
            flag_set,
            fields,
            category: part.category.clone(),
            state: part.state.clone(),
            hints,
            attachments,
            code: part.code.clone(),
            requires: part.requires.clone(),
            items: part
                .items
                .iter()
                .map(|i| crate::duel_store::ItemFields {
                    question: i.question.clone(),
                    answer: i.answer.clone(),
                    case_sensitive: i.case_sensitive,
                    points: i.points,
                    max_attempts: i.max_attempts,
                    answer_format: i.answer_format.clone(),
                })
                .collect(),
        });
    }
    Ok((fields, prepared))
}

/// Creates a new event from a bundle. Everything is validated before anything is written;
/// if a write still fails, the half made event is removed again.
pub async fn import(
    pool: &SqlitePool,
    bundle: &Bundle,
    options: ImportOptions,
    now: i64,
) -> Result<EventRow, ApiError> {
    let (mut fields, prepared) = prepare(bundle)?;
    if !options.keep_times {
        fields.registration_opens = None;
        fields.registration_closes = None;
        fields.starts_at = None;
        fields.ends_at = None;
        // Closing "at a time" needs the time that was just dropped.
        if fields.registration_policy == kymo_core::RegistrationPolicy::AtTime {
            fields.registration_policy = kymo_core::RegistrationPolicy::AtStart;
        }
    }
    fields.validate()?;
    let slug = slugify(&fields.name);
    if slug.is_empty() {
        return Err(bad("the event name needs at least one letter or digit"));
    }
    let mut tx = crate::db::begin_write(pool).await?;
    let event_id = event_store::insert(&mut tx, &fields, &slug, now).await?;
    tx.commit().await?;
    match fill(pool, event_id, bundle, prepared, options, now).await {
        Ok(()) => {
            if bundle.event.network_mode == "vpn" && options.vpn_available {
                event_store::set_network_mode(pool, event_id, "vpn").await?;
            }
            event_store::by_id(pool, event_id).await
        }
        Err(e) => {
            let _ = event_store::delete(pool, event_id).await;
            Err(e)
        }
    }
}

async fn fill(
    pool: &SqlitePool,
    event_id: i64,
    bundle: &Bundle,
    prepared: Vec<Prepared>,
    options: ImportOptions,
    now: i64,
) -> Result<(), ApiError> {
    let mut settings = bundle.settings.clone();
    if !options.keep_times {
        // A freeze belongs to the old schedule, like the other times.
        settings.freeze_at = None;
    }
    jeopardy_store::save_settings(pool, event_id, &settings).await?;
    let mut ids = HashMap::new();
    for c in &bundle.categories {
        ids.insert(
            c.name.clone(),
            store::category_insert(pool, event_id, &c.name, c.position).await?,
        );
    }
    // Parents are linked after every challenge exists, by title; a loop is refused there.
    let mut by_title: HashMap<String, i64> = HashMap::new();
    let mut links: Vec<(i64, String)> = Vec::new();
    for mut item in prepared {
        item.fields.category_id = *ids.get(&item.category).ok_or(ApiError::Internal)?;
        let id = store::challenge_insert(pool, event_id, &item.fields, now).await?;
        by_title.insert(item.fields.title.clone(), id);
        if let Some(parent) = &item.requires {
            links.push((id, parent.clone()));
        }
        store::apply_flag_set(pool, id, &item.flag_set).await?;
        for (content, cost, position) in &item.hints {
            store::hint_insert(pool, id, content, *cost, *position).await?;
        }
        for (name, mime, data, template) in &item.attachments {
            store::attachment_insert(pool, id, name, mime, data, *template).await?;
        }
        if let Some(code) = &item.code {
            crate::code::put_config(pool, id, code).await?;
        }
        if !item.items.is_empty() {
            crate::duel_store::replace_items(pool, id, &item.items).await?;
        }
        if item.requires_tag.is_some() || item.shareable || item.max_users_per_instance.is_some() {
            if item.shareable
                && let Some(reason) = store::not_shareable(&store::challenge_by_id(pool, id).await?)
            {
                return Err(bad(format!("{}: {reason}", item.fields.title)));
            }
            store::set_placement(
                pool,
                id,
                item.requires_tag.as_deref(),
                item.shareable,
                item.max_users_per_instance,
            )
            .await?;
        }
        if options.keep_state && item.state != "draft" {
            store::set_challenge_state(pool, id, &item.state).await?;
        }
    }
    for (id, parent) in links {
        let parent_id = *by_title.get(&parent).ok_or(ApiError::Internal)?;
        store::set_parent(pool, id, Some(parent_id)).await?;
    }
    if let Some(lab) = &bundle.lab {
        event_store::set_lab_hosts(
            pool,
            event_id,
            &event_store::LabHosts {
                placement: "single",
                fill_threshold_pct: lab.fill_threshold_pct,
                instance_mode: &lab.instance_mode,
                host_switching: lab.host_switching,
                expected_instances_per_player: lab.expected_instances_per_player,
                stop_on_solve: lab.stop_on_solve,
                hosts: &[],
            },
        )
        .await?;
    }
    if let Some(part) = &bundle.rounds {
        let rounds: Vec<crate::rounds::RoundInput> = part
            .rounds
            .iter()
            .map(|r| crate::rounds::RoundInput {
                name: r.name.clone(),
                minutes: r.minutes,
                // A set start belongs to the old schedule, like the other times.
                scheduled_at: r.scheduled_at.filter(|_| options.keep_times),
                keep_top: r.keep_top,
                min_flags: r.min_flags,
            })
            .collect();
        if part.enabled || !rounds.is_empty() {
            crate::rounds::configure(pool, event_id, part.enabled, Some(part.lock_late), &rounds)
                .await
                .map_err(|e| match e {
                    ApiError::BadRequest(m) => bad(format!("rounds: {m}")),
                    other => other,
                })?;
        }
    }
    Ok(())
}
