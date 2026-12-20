-- Why the endpoint that stopped a session did so, in its own word (one of a fixed list).
-- end_reason says who ended it; this says why, when that side told the server.
ALTER TABLE sessions ADD COLUMN end_detail text;
