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

-- The link in a "forgot my password" email. One for each person, so a new one ends the old one.
CREATE TABLE password_resets (
    user_id    uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL
);

ALTER TABLE settings DROP CONSTRAINT settings_section_check;
ALTER TABLE settings ADD CONSTRAINT settings_section_check CHECK (section IN ('security','relay','retention','backup','devices','email'));
