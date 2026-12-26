-- A passkey can also confirm that it is you. Such a ceremony belongs to the sign-in that asked
-- for it: finished in another browser it proves nothing.
ALTER TABLE webauthn_ceremonies DROP CONSTRAINT webauthn_ceremonies_kind_check;
ALTER TABLE webauthn_ceremonies ADD CONSTRAINT webauthn_ceremonies_kind_check CHECK (kind IN ('register','sign_in','step_up'));
ALTER TABLE webauthn_ceremonies ADD COLUMN web_session_id uuid REFERENCES web_sessions(id) ON DELETE CASCADE;
ALTER TABLE webauthn_ceremonies ADD CONSTRAINT webauthn_ceremonies_step_up
    CHECK (kind <> 'step_up' OR (web_session_id IS NOT NULL AND user_id IS NOT NULL));

-- The link of `remvanta reset-owner`. One row for each owner, so a new link ends the old one.
CREATE TABLE owner_resets (
    user_id    uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE,
    expires_at timestamptz NOT NULL
);
