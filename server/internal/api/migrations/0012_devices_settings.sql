-- A section of settings for how computers are added: whether new ones may ask.
ALTER TABLE settings DROP CONSTRAINT settings_section_check;
ALTER TABLE settings ADD CONSTRAINT settings_section_check CHECK (section IN ('security','relay','retention','backup','devices'));
