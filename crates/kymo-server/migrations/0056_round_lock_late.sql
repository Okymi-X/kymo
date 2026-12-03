-- Whether a participant who registers after a round with a cut is over starts locked after it.
-- On by default, which is how rounds behaved before this option.
ALTER TABLE event ADD COLUMN rounds_lock_late INTEGER NOT NULL DEFAULT 1;
