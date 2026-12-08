-- A referee or monitor can forward a report they cannot resolve. From then on only an admin may take,
-- answer or resolve it; everyone with access can still read it.
ALTER TABLE ticket ADD COLUMN escalated_at INTEGER;
ALTER TABLE ticket ADD COLUMN escalated_by INTEGER REFERENCES user(id) ON DELETE SET NULL;
CREATE INDEX ticket_by_escalation ON ticket (escalated_at) WHERE escalated_at IS NOT NULL;
