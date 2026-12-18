-- A browser that watches a device from the console is a device of its own kind: it has a
-- key, it can only view, it belongs to the person who registered it and to no group.
ALTER TABLE devices DROP CONSTRAINT devices_platform_check;
ALTER TABLE devices ADD CONSTRAINT devices_platform_check CHECK (platform IN ('macos','windows','linux','browser'));
ALTER TABLE devices ALTER COLUMN group_id DROP NOT NULL;
ALTER TABLE devices ADD COLUMN viewer_user_id uuid REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE devices ADD CONSTRAINT devices_browser_shape CHECK ((platform = 'browser') = (viewer_user_id IS NOT NULL) AND (platform = 'browser') = (group_id IS NULL));
CREATE INDEX devices_viewer ON devices (viewer_user_id) WHERE viewer_user_id IS NOT NULL AND revoked_at IS NULL;
