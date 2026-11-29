use std::str::FromStr;

use kymo_core::Role;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::error::ApiError;
use crate::text::is_hidden_char;

const MIN_USERNAME: usize = 3;
const MAX_USERNAME: usize = 32;
const MAX_EMAIL: usize = 254;
pub const MAX_DISPLAY_NAME: usize = 40;
pub const MAX_BIO: usize = 500;
const SETTING_REGISTRATION: &str = "registration_open";
const SETTING_CONTACT: &str = "contact";
pub const MAX_CONTACT: usize = 200;

#[derive(Debug, Clone, FromRow)]
pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub email: Option<String>,
    pub password_hash: String,
    pub role: String,
    pub banned: bool,
    pub display_name: String,
    pub bio: String,
    pub created_at: i64,
}

/// What the API shows about an account. Never carries the password hash.
#[derive(Debug, Clone, Serialize)]
pub struct UserOut {
    pub id: i64,
    pub username: String,
    pub email: Option<String>,
    pub role: Role,
    pub banned: bool,
    pub display_name: String,
    pub bio: String,
    pub created_at: i64,
}

impl TryFrom<UserRow> for UserOut {
    type Error = ApiError;

    fn try_from(row: UserRow) -> Result<Self, ApiError> {
        Ok(UserOut {
            role: Role::from_str(&row.role).map_err(|_| ApiError::Internal)?,
            id: row.id,
            username: row.username,
            email: row.email,
            banned: row.banned,
            display_name: row.display_name,
            bio: row.bio,
            created_at: row.created_at,
        })
    }
}

/// Names that read as the platform or its staff.
const RESERVED_USERNAMES: &[&str] = &[
    "admin",
    "administrator",
    "root",
    "system",
    "kymo",
    "staff",
    "organizer",
    "organiser",
    "moderator",
    "support",
    "official",
];

/// Refuses a display name that is another account's username, which would let a player pass for
/// that account on the scoreboard.
pub async fn check_display_name_free(
    pool: &SqlitePool,
    user_id: i64,
    name: &str,
) -> Result<(), ApiError> {
    let other: Option<i64> =
        sqlx::query_scalar("SELECT id FROM user WHERE username = ? COLLATE NOCASE AND id <> ?")
            .bind(name)
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    if other.is_some()
        || RESERVED_USERNAMES
            .iter()
            .any(|r| r.eq_ignore_ascii_case(name))
    {
        return Err(ApiError::Conflict(
            "that display name is another account's username, choose another".into(),
        ));
    }
    Ok(())
}

pub fn check_username(raw: &str) -> Result<&str, ApiError> {
    let len = raw.chars().count();
    let ok = (MIN_USERNAME..=MAX_USERNAME).contains(&len)
        && !crate::text::screened(raw).any(is_hidden_char)
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok
        && RESERVED_USERNAMES
            .iter()
            .any(|r| r.eq_ignore_ascii_case(raw))
    {
        return Err(ApiError::BadRequest(
            "that username is reserved, because players would take it for staff".into(),
        ));
    }
    if ok {
        Ok(raw)
    } else {
        Err(ApiError::BadRequest(format!(
            "the username is {MIN_USERNAME} to {MAX_USERNAME} characters: letters, digits, _ and -"
        )))
    }
}

/// Returns the lowercase email, or an error when it is clearly not one.
pub fn check_email(raw: &str) -> Result<String, ApiError> {
    let email = raw.trim().to_lowercase();
    let valid = email.len() <= MAX_EMAIL
        && !crate::text::screened(&email).any(|c| is_hidden_char(c) || c.is_whitespace())
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        });
    if valid {
        Ok(email)
    } else {
        Err(ApiError::BadRequest(
            "that email address is not valid".into(),
        ))
    }
}

pub fn check_display_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if let Some(found) = crate::text::first_hidden(name, &[]) {
        return Err(crate::text::hidden_error("the display name", &found));
    }
    if name.is_empty() || name.chars().count() > MAX_DISPLAY_NAME {
        return Err(ApiError::BadRequest(format!(
            "the display name is 1 to {MAX_DISPLAY_NAME} characters"
        )));
    }
    Ok(name.to_owned())
}

pub fn check_bio(raw: &str) -> Result<String, ApiError> {
    let bio = crate::text::normalize_lines(raw.trim());
    if let Some(found) = crate::text::first_hidden(&bio, &['\n']) {
        return Err(crate::text::hidden_error("the bio", &found));
    }
    if bio.chars().count() > MAX_BIO {
        return Err(ApiError::BadRequest(format!(
            "the bio is at most {MAX_BIO} characters"
        )));
    }
    Ok(bio)
}

pub async fn registration_open(pool: &SqlitePool) -> Result<bool, ApiError> {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM setting WHERE key = ?")
        .bind(SETTING_REGISTRATION)
        .fetch_optional(pool)
        .await?;
    Ok(stored.is_none_or(|json| json != "false"))
}

/// How visitors reach an organizer to get an account, shown where sign-ups are closed.
pub async fn contact(pool: &SqlitePool) -> Result<String, ApiError> {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM setting WHERE key = ?")
        .bind(SETTING_CONTACT)
        .fetch_optional(pool)
        .await?;
    Ok(stored.unwrap_or_default())
}

pub async fn set_contact(pool: &SqlitePool, raw: &str) -> Result<String, ApiError> {
    let text = raw.trim();
    if text.chars().count() > MAX_CONTACT
        || crate::text::screened(text).any(|c| is_hidden_char(c) || c == '\n')
    {
        return Err(ApiError::BadRequest(format!(
            "the contact line is at most {MAX_CONTACT} characters of plain text on one line"
        )));
    }
    sqlx::query("INSERT INTO setting (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(SETTING_CONTACT)
        .bind(text)
        .execute(pool)
        .await?;
    Ok(text.to_owned())
}

pub async fn set_registration_open(pool: &SqlitePool, open: bool) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO setting (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(SETTING_REGISTRATION)
        .bind(if open { "true" } else { "false" })
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn create(
    pool: &SqlitePool,
    username: &str,
    email: Option<&str>,
    password_hash: &str,
    now: i64,
) -> Result<i64, ApiError> {
    let taken: Option<i64> = sqlx::query_scalar("SELECT id FROM user WHERE username = ?")
        .bind(username)
        .fetch_optional(pool)
        .await?;
    if taken.is_some() {
        return Err(ApiError::Conflict("that username is taken".into()));
    }
    if let Some(email) = email {
        let taken: Option<i64> = sqlx::query_scalar("SELECT id FROM user WHERE email = ?")
            .bind(email)
            .fetch_optional(pool)
            .await?;
        if taken.is_some() {
            return Err(ApiError::Conflict(
                "that email is already registered".into(),
            ));
        }
    }
    let done = sqlx::query(
        "INSERT INTO user (username, email, password_hash, display_name, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(username)
    .bind(email)
    .bind(password_hash)
    .bind(username)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(done.last_insert_rowid())
}

pub async fn by_username(pool: &SqlitePool, username: &str) -> Result<Option<UserRow>, ApiError> {
    Ok(sqlx::query_as("SELECT * FROM user WHERE username = ?")
        .bind(username)
        .fetch_optional(pool)
        .await?)
}

pub async fn by_id(pool: &SqlitePool, id: i64) -> Result<UserRow, ApiError> {
    Ok(sqlx::query_as("SELECT * FROM user WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?)
}

pub async fn update_profile(
    pool: &SqlitePool,
    id: i64,
    display_name: Option<&str>,
    bio: Option<&str>,
) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE user SET display_name = COALESCE(?, display_name), bio = COALESCE(?, bio) WHERE id = ?",
    )
    .bind(display_name)
    .bind(bio)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Sets or clears (empty) the email of an account. A taken address is a conflict.
pub async fn set_email(pool: &SqlitePool, id: i64, email: Option<&str>) -> Result<(), ApiError> {
    sqlx::query("UPDATE user SET email = ? WHERE id = ?")
        .bind(email)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(db) if db.is_unique_violation() => {
                ApiError::Conflict("another account uses that email address".into())
            }
            _ => e.into(),
        })?;
    Ok(())
}

pub async fn set_password(pool: &SqlitePool, id: i64, hash: &str) -> Result<(), ApiError> {
    sqlx::query("UPDATE user SET password_hash = ? WHERE id = ?")
        .bind(hash)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Serialize)]
pub struct UserPage {
    pub items: Vec<UserOut>,
    pub total: i64,
    pub page: i64,
    pub per_page: i64,
}

/// Escapes LIKE wildcards so a search for `%` finds a literal percent sign.
pub(crate) fn like_pattern(query: &str) -> String {
    let mut out = String::from("%");
    for c in query.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

pub async fn list(
    pool: &SqlitePool,
    query: Option<&str>,
    page: i64,
    per_page: i64,
) -> Result<UserPage, ApiError> {
    let pattern = like_pattern(query.unwrap_or(""));
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user WHERE username != 'kymo:organizer' AND (username LIKE ?1 ESCAPE '\\' OR COALESCE(email, '') LIKE ?1 ESCAPE '\\')",
    )
    .bind(&pattern)
    .fetch_one(pool)
    .await?;
    let rows: Vec<UserRow> = sqlx::query_as(
        "SELECT * FROM user WHERE username != 'kymo:organizer' AND (username LIKE ?1 ESCAPE '\\' OR COALESCE(email, '') LIKE ?1 ESCAPE '\\') ORDER BY id LIMIT ?2 OFFSET ?3",
    )
    .bind(&pattern)
    .bind(per_page)
    .bind((page - 1) * per_page)
    .fetch_all(pool)
    .await?;
    Ok(UserPage {
        items: rows
            .into_iter()
            .map(UserOut::try_from)
            .collect::<Result<_, _>>()?,
        total,
        page,
        per_page,
    })
}

/// Changes the role and/or the ban flag. A ban also ends the user's sessions.
pub async fn moderate(
    pool: &SqlitePool,
    id: i64,
    role: Option<Role>,
    banned: Option<bool>,
) -> Result<(), ApiError> {
    let mut tx = crate::db::begin_write(pool).await?;
    let done = sqlx::query(
        "UPDATE user SET role = COALESCE(?, role), banned = COALESCE(?, banned) WHERE id = ?",
    )
    .bind(role.map(Role::as_str))
    .bind(banned)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    if banned == Some(true) {
        sqlx::query("DELETE FROM token WHERE user_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The built-in account that holds the notices of the server-password organizer (migration 0051).
pub const CONSOLE_USERNAME: &str = "kymo:organizer";

/// Its id, if the migration has made it.
pub async fn console_id(pool: &SqlitePool) -> Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM user WHERE username = ?")
        .bind(CONSOLE_USERNAME)
        .fetch_optional(pool)
        .await
}
