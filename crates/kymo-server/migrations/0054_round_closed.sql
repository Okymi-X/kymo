-- When a round is over, the challenges deployed for it are retired. This remembers that it was done.
ALTER TABLE event_round ADD COLUMN closed_at INTEGER;
