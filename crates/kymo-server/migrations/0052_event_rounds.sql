-- Rounds (manches) inside one Jeopardy event. An option: off by default, and an event that does
-- not use it behaves exactly as before.
--
-- A round has a length and a countdown players see, apart from the event's own clock. An
-- organizer starts and ends each round by hand and releases its challenges by hand.
-- A participant who does not continue is locked, not removed: they stay on the scoreboard and
-- see the same pages, but the challenges are closed to them.
ALTER TABLE event ADD COLUMN rounds_enabled INTEGER NOT NULL DEFAULT 0;

CREATE TABLE event_round (
    event_id   INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    number     INTEGER NOT NULL,
    name       TEXT    NOT NULL DEFAULT '',
    minutes    INTEGER NOT NULL,
    started_at INTEGER,
    ended_at   INTEGER,
    PRIMARY KEY (event_id, number)
);

ALTER TABLE event_participant ADD COLUMN locked_at INTEGER;
-- The round after which this participant was locked, for the organizer's list.
ALTER TABLE event_participant ADD COLUMN locked_after_round INTEGER;
