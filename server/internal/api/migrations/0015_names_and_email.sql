-- First and last name. `display_name` stays what is shown everywhere: the two together.
ALTER TABLE users ADD COLUMN first_name text NOT NULL DEFAULT '';
ALTER TABLE users ADD COLUMN last_name text NOT NULL DEFAULT '';
UPDATE users SET display_name = trim(regexp_replace(display_name, '\s+', ' ', 'g')) WHERE display_name <> '';
UPDATE users SET first_name = regexp_replace(display_name, ' \S+$', ''),
    last_name = CASE WHEN position(' ' in display_name) > 0 THEN regexp_replace(display_name, '^.* ', '') ELSE '' END
    WHERE display_name <> '';

-- The picture of a person, always a PNG this server wrote itself.
CREATE TABLE user_pictures (
    user_id    uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    png        bytea NOT NULL,
    changed_at timestamptz NOT NULL
);

-- The links in "forgot my password" emails. A few can be open for one person at once: a stranger who asks for
-- another must not end the one the person has.
CREATE TABLE password_resets (
    token_hash bytea PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX password_resets_user ON password_resets (user_id);

ALTER TABLE settings DROP CONSTRAINT settings_section_check;
ALTER TABLE settings ADD CONSTRAINT settings_section_check CHECK (section IN ('security','relay','retention','backup','devices','email'));
