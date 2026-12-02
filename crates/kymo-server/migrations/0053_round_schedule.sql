-- A round can start by itself at a set time (otherwise an organizer starts it by hand), and says
-- how many top places continue after it.
ALTER TABLE event_round ADD COLUMN scheduled_at INTEGER;
ALTER TABLE event_round ADD COLUMN keep_top INTEGER;
