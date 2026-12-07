-- The challenge list counts one participant's attempts on every challenge at once. The older index
-- starts with the challenge, so that count would read the whole table; this one starts with the
-- participant and covers the count without touching the rows.
CREATE INDEX submission_by_scorer ON submission (participant_kind, participant_id, challenge_id, verdict);
