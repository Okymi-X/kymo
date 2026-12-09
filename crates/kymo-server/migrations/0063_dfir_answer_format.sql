-- What a DFIR question expects its answer to look like (for example "YYYY-MM-DD HH:MM:SS"). Players see it in the
-- answer box; it is not checked, only shown. Empty for a question with no hint.
ALTER TABLE dfir_item ADD COLUMN answer_format TEXT NOT NULL DEFAULT '';
