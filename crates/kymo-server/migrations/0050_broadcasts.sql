-- Messages organizers send to many players at once: the whole platform or one event's players.
-- Each recipient gets an `announcement` notice whose dedupe key is `broadcast:<id>`, so the
-- message can be counted (sent, read) and withdrawn later.
CREATE TABLE broadcast (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at   INTEGER NOT NULL,
    sender_id    INTEGER REFERENCES user(id) ON DELETE SET NULL,
    sender_name  TEXT NOT NULL,
    event_id     INTEGER REFERENCES event(id) ON DELETE CASCADE,
    severity     TEXT NOT NULL CHECK (severity IN ('info', 'success', 'warning', 'error')),
    title        TEXT NOT NULL,
    body         TEXT NOT NULL DEFAULT '',
    banner       INTEGER NOT NULL DEFAULT 0,
    expires_at   INTEGER,
    recipients   INTEGER NOT NULL DEFAULT 0,
    withdrawn_at INTEGER
);
CREATE INDEX broadcast_created ON broadcast (created_at);
