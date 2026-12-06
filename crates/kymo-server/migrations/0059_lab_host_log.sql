-- What each lab host did (create, inject-failed, remove, reconcile...), copied from the host's own
-- log, which is a short list in its memory. The platform pulls it every few seconds, so a restart
-- of the lab host or a long outage loses nothing that was already pulled, and the SIEM reads it
-- from here. A line seen twice is stored once.
CREATE TABLE lab_host_log (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    lab_host_id INTEGER NOT NULL REFERENCES lab_host(id) ON DELETE CASCADE,
    at          INTEGER NOT NULL,
    action      TEXT NOT NULL,
    name        TEXT NOT NULL,
    detail      TEXT NOT NULL DEFAULT '',
    UNIQUE (lab_host_id, at, action, name, detail)
);
CREATE INDEX lab_host_log_at ON lab_host_log (at);
