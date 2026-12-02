-- An optional condition to continue after a round: at least this many flags found in all.
ALTER TABLE event_round ADD COLUMN min_flags INTEGER;
