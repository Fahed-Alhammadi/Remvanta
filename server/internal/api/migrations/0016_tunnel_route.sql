-- Route "server": the session's data goes through this server in a WebSocket of each end, sealed from
-- end to end. "gateway" stays for the sessions from before 0.11.0.
ALTER TABLE sessions DROP CONSTRAINT sessions_route_check;
ALTER TABLE sessions ADD CONSTRAINT sessions_route_check CHECK (route IN ('direct','relay','server','gateway'));

-- What each end said last. The session's route is worked out from both.
ALTER TABLE sessions ADD COLUMN host_route text CHECK (host_route IN ('direct','relay','server'));
ALTER TABLE sessions ADD COLUMN controller_route text CHECK (controller_route IN ('direct','relay','server'));
