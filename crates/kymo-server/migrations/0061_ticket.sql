-- Help requests: problems that signed in players send to the organizers, and the conversation about each.
-- A ticket belongs to one player; staff are not listed on it, they only take or release it.
CREATE TABLE ticket (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id        INTEGER NOT NULL REFERENCES user(id) ON DELETE CASCADE,
    event_id       INTEGER REFERENCES event(id) ON DELETE SET NULL,
    challenge_id   INTEGER REFERENCES challenge(id) ON DELETE SET NULL,
    category       TEXT NOT NULL,
    subject        TEXT NOT NULL,
    -- open: the player is waiting. answered: staff spoke last. resolved: finished, kept as history.
    state          TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'answered', 'resolved')),
    assignee_id    INTEGER REFERENCES user(id) ON DELETE SET NULL,
    claimed_at     INTEGER,
    -- What the platform knew when the report was made (the player's last instance), as JSON.
    context        TEXT NOT NULL DEFAULT '{}',
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    -- When the player last wrote, and when staff last wrote (an internal note does not count).
    last_player_at INTEGER NOT NULL,
    last_staff_at  INTEGER,
    -- The newest staff message the player has read, so a reply shows as unread until opened.
    player_seen    INTEGER NOT NULL DEFAULT 0,
    resolved_at    INTEGER,
    resolved_by    INTEGER REFERENCES user(id) ON DELETE SET NULL
);
CREATE INDEX ticket_by_user ON ticket (user_id, state, updated_at);
CREATE INDEX ticket_by_state ON ticket (state, last_player_at);
CREATE INDEX ticket_by_assignee ON ticket (assignee_id, state);
CREATE INDEX ticket_by_event ON ticket (event_id, state);

CREATE TABLE ticket_message (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    ticket_id  INTEGER NOT NULL REFERENCES ticket(id) ON DELETE CASCADE,
    author_id  INTEGER REFERENCES user(id) ON DELETE SET NULL,
    -- player, staff, or system (a state change written into the thread)
    kind       TEXT NOT NULL CHECK (kind IN ('player', 'staff', 'system')),
    -- A staff only note: never sent to the player.
    internal   INTEGER NOT NULL DEFAULT 0,
    body       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX ticket_message_by_ticket ON ticket_message (ticket_id, id);
CREATE INDEX ticket_message_by_author ON ticket_message (author_id, created_at);
