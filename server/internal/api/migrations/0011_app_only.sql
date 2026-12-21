-- When the Windows service takes over a PC the app had added, the app keeps an entry of
-- its own to connect to other computers from there. Nobody connects to such an entry.
ALTER TABLE devices ADD COLUMN app_only boolean NOT NULL DEFAULT false;
-- The device whose place this one took, so the console can say where a PC came from.
ALTER TABLE devices ADD COLUMN handover_from uuid REFERENCES devices(id);
