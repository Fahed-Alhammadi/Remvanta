-- Unattended sessions (Phase 4): a session that started without a person at the host
-- answering. It needs the policy to allow it, the host's own local switch, and a recent
-- proof of who is asking. The row remembers which kind it was.
ALTER TABLE sessions ADD COLUMN unattended boolean NOT NULL DEFAULT false;
