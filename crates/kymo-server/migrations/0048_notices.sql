-- Notices: one row per recipient, written only by `crate::notify`. A team notice writes one row
-- per member. Rows that are only pushed live (persist off) are never stored, so `persist` is
-- always 1 today; it is kept so the row says how it was made.
CREATE TABLE notice (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id      INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    event_id     INTEGER REFERENCES event(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL,
    severity     TEXT NOT NULL CHECK (severity IN ('info', 'success', 'warning', 'error')),
    title        TEXT NOT NULL,
    body         TEXT NOT NULL DEFAULT '',
    link         TEXT,
    data         TEXT NOT NULL DEFAULT '{}',
    persist      INTEGER NOT NULL DEFAULT 1,
    dedupe_key   TEXT,
    created_at   INTEGER NOT NULL,
    read_at      INTEGER,
    dismissed_at INTEGER,
    expires_at   INTEGER
);
CREATE INDEX notice_inbox ON notice (user_id, read_at, created_at);
CREATE INDEX notice_dedupe ON notice (user_id, dedupe_key) WHERE dedupe_key IS NOT NULL;
CREATE INDEX notice_created ON notice (created_at);
