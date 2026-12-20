-- Computers reached by RDP or VNC through the server (0.2.0).
-- Such a computer runs nothing of ours: it has an address and maybe a stored sign-in, and no
-- device key. A session with it has no controller device (the browser needs none) and the
-- route "gateway".
ALTER TABLE devices ADD COLUMN connection text NOT NULL DEFAULT 'app' CHECK (connection IN ('app','rdp','vnc'));
ALTER TABLE devices ADD COLUMN gateway_host text;
ALTER TABLE devices ADD COLUMN gateway_port integer;
ALTER TABLE devices ADD COLUMN gateway_options jsonb;
-- The user name and password, sealed with the server's master key. NULL: asked at each connection.
ALTER TABLE devices ADD COLUMN gateway_secret bytea;
ALTER TABLE devices ALTER COLUMN public_key DROP NOT NULL;
ALTER TABLE devices ALTER COLUMN key_protection DROP NOT NULL;
ALTER TABLE devices DROP CONSTRAINT devices_platform_check;
ALTER TABLE devices ADD CONSTRAINT devices_platform_check CHECK (platform IN ('macos','windows','linux','browser','other'));
ALTER TABLE devices ADD CONSTRAINT devices_connection_shape CHECK (
    (connection = 'app' AND public_key IS NOT NULL AND key_protection IS NOT NULL
        AND gateway_host IS NULL AND gateway_port IS NULL AND gateway_options IS NULL AND gateway_secret IS NULL)
    OR (connection <> 'app' AND public_key IS NULL AND key_protection IS NULL AND platform = 'other'
        AND gateway_host IS NOT NULL AND gateway_port BETWEEN 1 AND 65535 AND gateway_options IS NOT NULL));

ALTER TABLE sessions ALTER COLUMN controller_device_id DROP NOT NULL;
ALTER TABLE sessions DROP CONSTRAINT sessions_route_check;
ALTER TABLE sessions ADD CONSTRAINT sessions_route_check CHECK (route IN ('direct','relay','gateway'));
