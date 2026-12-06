-- Indexes for queries that scanned a whole table (found with EXPLAIN QUERY PLAN).
-- A DFIR answer counts the attempts at its question; deleting a question nulls its submissions.
CREATE INDEX submission_by_item ON submission (item_id, participant_kind, participant_id)
    WHERE item_id IS NOT NULL;
-- A multi flag submit reads what the participant already found of that challenge.
CREATE INDEX flag_solve_by_challenge ON flag_solve (challenge_id, participant_id);
-- The admin instance list and search of one event.
CREATE INDEX instance_by_event ON instance (event_id, id);
-- Expired session cleanup.
CREATE INDEX token_expiry ON token (expires_at) WHERE expires_at IS NOT NULL;
