-- When the person who asked for a session last proved a second sign-in step, as the
-- server knew it at the request. The server signs it into the statement a host checks
-- before it lets someone in with nobody there. Empty for a person without two-step sign-in.
ALTER TABLE sessions ADD COLUMN user_verified_at timestamptz;
