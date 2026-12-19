-- A policy can keep the clipboard out of unattended sessions. Nobody is at the host in such a
-- session, so nobody there sees its clipboard being read. On by default: it is the same as before.
ALTER TABLE policies ADD COLUMN unattended_clipboard_allowed boolean NOT NULL DEFAULT true;
