-- Several lab hosts for one event, a guard on every lab host, and instances shared by the
-- participants of an event. The defaults keep every existing event as it was: one host,
-- dedicated instances.

-- What a lab host can run (`docker`, `vm`, `windows`, anything the organizer names) and how it
-- is protected. `guard_pct` null switches the guard off; `headroom_mb` null keeps the larger of
-- 4 GiB and 10 percent of the memory for the machine itself; `settle_secs` null counts a new
-- instance at its manifest memory for 20 seconds (container) or its boot time (machine).
ALTER TABLE lab_host ADD COLUMN tags TEXT NOT NULL DEFAULT '';
ALTER TABLE lab_host ADD COLUMN placement_enabled INTEGER NOT NULL DEFAULT 1;
ALTER TABLE lab_host ADD COLUMN guard_pct INTEGER DEFAULT 90 CHECK (guard_pct IS NULL OR guard_pct BETWEEN 1 AND 100);
ALTER TABLE lab_host ADD COLUMN headroom_mb INTEGER CHECK (headroom_mb IS NULL OR headroom_mb >= 0);
ALTER TABLE lab_host ADD COLUMN capacity_basis TEXT NOT NULL DEFAULT 'actual' CHECK (capacity_basis IN ('actual', 'manifest'));
ALTER TABLE lab_host ADD COLUMN alert_critical_pct INTEGER NOT NULL DEFAULT 95 CHECK (alert_critical_pct BETWEEN 1 AND 100);
ALTER TABLE lab_host ADD COLUMN settle_secs INTEGER CHECK (settle_secs IS NULL OR settle_secs BETWEEN 0 AND 3600);

-- What the lab host last said about its machine, so pages and placement need no call out.
ALTER TABLE lab_host ADD COLUMN mem_total_mb INTEGER;
ALTER TABLE lab_host ADD COLUMN mem_used_mb INTEGER;
ALTER TABLE lab_host ADD COLUMN memory_starting_mb INTEGER;
ALTER TABLE lab_host ADD COLUMN memory_reserved_mb INTEGER;
ALTER TABLE lab_host ADD COLUMN disk_total_mb INTEGER;
ALTER TABLE lab_host ADD COLUMN disk_free_mb INTEGER;
ALTER TABLE lab_host ADD COLUMN cpu_pct INTEGER;
ALTER TABLE lab_host ADD COLUMN running INTEGER;
ALTER TABLE lab_host ADD COLUMN starting INTEGER;
ALTER TABLE lab_host ADD COLUMN max_instances INTEGER;
ALTER TABLE lab_host ADD COLUMN fullness INTEGER;
ALTER TABLE lab_host ADD COLUMN guard_active INTEGER NOT NULL DEFAULT 0;

-- How an event uses its lab hosts. `single` is the event's own lab_host_id, as before.
ALTER TABLE event ADD COLUMN placement TEXT NOT NULL DEFAULT 'single'
    CHECK (placement IN ('single', 'load_balance', 'fill_first'));
ALTER TABLE event ADD COLUMN fill_threshold_pct INTEGER NOT NULL DEFAULT 80
    CHECK (fill_threshold_pct BETWEEN 1 AND 100);
ALTER TABLE event ADD COLUMN instance_mode TEXT NOT NULL DEFAULT 'dedicated'
    CHECK (instance_mode IN ('dedicated', 'shared'));
ALTER TABLE event ADD COLUMN host_switching INTEGER NOT NULL DEFAULT 1;
-- How many instances a player who has started nothing yet is expected to run, for placement.
ALTER TABLE event ADD COLUMN expected_instances_per_player INTEGER NOT NULL DEFAULT 1
    CHECK (expected_instances_per_player BETWEEN 1 AND 20);
-- Stop a participant's instance once they have finished its challenge.
ALTER TABLE event ADD COLUMN stop_on_solve INTEGER NOT NULL DEFAULT 1;

-- The hosts of an aggregated event, in the organizer's order (fill_first follows it).
CREATE TABLE event_lab_host (
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    lab_host_id INTEGER NOT NULL REFERENCES lab_host(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    PRIMARY KEY (event_id, lab_host_id)
);

-- The one host a participant uses in an aggregated event. `used` is set by the first profile
-- download or instance start; until then the platform may move them silently.
CREATE TABLE event_host_assignment (
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    scorer_kind TEXT NOT NULL,
    scorer_id   INTEGER NOT NULL,
    lab_host_id INTEGER NOT NULL REFERENCES lab_host(id) ON DELETE CASCADE,
    assigned_at INTEGER NOT NULL,
    used        INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (event_id, scorer_kind, scorer_id)
);
CREATE INDEX event_host_assignment_by_host ON event_host_assignment (event_id, lab_host_id);

-- What a challenge needs from a host, and whether a shared event may share its instance.
-- Shareable is off by default: a challenge that keeps state (uploads, accounts, a database) or
-- gives a root shell must not be shared without the organizer saying so.
ALTER TABLE challenge ADD COLUMN requires_tag TEXT;
ALTER TABLE challenge ADD COLUMN shareable INTEGER NOT NULL DEFAULT 0;
ALTER TABLE challenge ADD COLUMN max_users_per_instance INTEGER
    CHECK (max_users_per_instance IS NULL OR max_users_per_instance BETWEEN 1 AND 10000);

-- The participants using a shared instance. A start attaches, a stop leaves, the last leave
-- removes the instance. The instance's own owner columns say only that it is shared.
CREATE TABLE instance_user (
    instance_id INTEGER NOT NULL REFERENCES instance(id) ON DELETE CASCADE,
    scorer_kind TEXT NOT NULL,
    scorer_id   INTEGER NOT NULL,
    joined_at   INTEGER NOT NULL,
    PRIMARY KEY (instance_id, scorer_kind, scorer_id)
);
CREATE INDEX instance_user_by_scorer ON instance_user (scorer_kind, scorer_id);

-- A participant can have labs on more than one host over time (after a switch, or for a
-- challenge pinned to another host), so the lab is one per participant and host.
CREATE TABLE vpn_lab_new (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    idx          INTEGER NOT NULL UNIQUE,
    event_id     INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    scorer_kind  TEXT NOT NULL,
    scorer_id    INTEGER NOT NULL,
    network      TEXT NOT NULL UNIQUE,
    created_at   INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    lab_host_id  INTEGER NOT NULL DEFAULT 0,
    UNIQUE (event_id, scorer_kind, scorer_id, lab_host_id)
);
INSERT INTO vpn_lab_new (id, idx, event_id, scorer_kind, scorer_id, network, created_at, last_used_at, lab_host_id)
    SELECT id, idx, event_id, scorer_kind, scorer_id, network, created_at, last_used_at, lab_host_id FROM vpn_lab;
DROP TABLE vpn_lab;
ALTER TABLE vpn_lab_new RENAME TO vpn_lab;

-- Health of every lab host over time: raw every 30 seconds for 48 hours, then 5 minute
-- averages (`step` 300) for 30 days.
CREATE TABLE lab_host_sample (
    lab_host_id   INTEGER NOT NULL REFERENCES lab_host(id) ON DELETE CASCADE,
    at            INTEGER NOT NULL,
    step          INTEGER NOT NULL DEFAULT 0,
    reachable     INTEGER NOT NULL,
    mem_used_mb   INTEGER,
    mem_total_mb  INTEGER,
    cpu_pct       INTEGER,
    disk_free_mb  INTEGER,
    disk_total_mb INTEGER,
    running       INTEGER,
    starting      INTEGER,
    fullness      INTEGER,
    guard_active  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX lab_host_sample_by_host ON lab_host_sample (lab_host_id, step, at);

-- Which lab host alerts are on, so each condition is told once (critical again every 15
-- minutes) and its end is told too. `subject` is `host:<id>` or `event:<id>` (every VPN full).
CREATE TABLE lab_alert_state (
    subject          TEXT NOT NULL,
    kind             TEXT NOT NULL,
    since            INTEGER NOT NULL,
    last_notified_at INTEGER NOT NULL,
    PRIMARY KEY (subject, kind)
);
