-- The browser's own random id (x-kymo-device), so people behind one public address can be
-- told apart in the monitor. Empty for callers that send none (scripts, older clients).
ALTER TABLE request_log ADD COLUMN device TEXT NOT NULL DEFAULT '';
