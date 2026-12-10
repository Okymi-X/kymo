-- Whether players, not only staff, can see who solved a challenge and when (the "Solved by" tab of the
-- challenge dialog). Off unless the organizer ticks it for the event.
ALTER TABLE event_jeopardy ADD COLUMN show_solvers INTEGER NOT NULL DEFAULT 0;
