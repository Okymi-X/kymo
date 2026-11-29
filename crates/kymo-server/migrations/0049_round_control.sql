-- How challenge matches open and end (see ARCHITECTURE, Challenge-based tournament matches).
-- `auto`: a match's clock starts when a player first opens it. `manual`: an organizer or a
-- referee starts each round, and every match of the round counts down from that moment.
ALTER TABLE tournament ADD COLUMN challenge_round_start TEXT NOT NULL DEFAULT 'auto'
    CHECK (challenge_round_start IN ('auto', 'manual'));
-- `points`: the higher score when both sides are done or time is up. `race`: the first side to
-- solve every challenge of the match wins at once.
ALTER TABLE tournament ADD COLUMN challenge_win TEXT NOT NULL DEFAULT 'points'
    CHECK (challenge_win IN ('points', 'race'));

-- The rounds an organizer or referee started, for tournaments that start rounds by hand.
CREATE TABLE duel_round (
    tournament_id INTEGER NOT NULL REFERENCES tournament(id) ON DELETE CASCADE,
    stage         TEXT NOT NULL,
    round         INTEGER NOT NULL,
    started_at    INTEGER NOT NULL,
    started_by    INTEGER,
    PRIMARY KEY (tournament_id, stage, round)
);
