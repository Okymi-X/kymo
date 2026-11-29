-- The account that holds notices for whoever runs the platform with the server password (that
-- session has no account of its own). The name cannot be signed up for and the password hash
-- verifies nothing, so nobody can sign in as it; user lists and searches leave it out. Its id is
-- 0, below every real account, so the ids people get are the same as without it.
INSERT OR IGNORE INTO user (id, username, password_hash, role, display_name, created_at)
VALUES (0, 'kymo:organizer', '!', 'admin', 'Organizers', CAST(strftime('%s', 'now') AS INTEGER));
