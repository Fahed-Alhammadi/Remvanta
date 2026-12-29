-- A deleted person. The row stays without an address, a password and a second step, because past sessions name it.
-- `status` is 'disabled' with it. The username and the address are free for somebody else.
ALTER TABLE users ADD COLUMN deleted_at timestamptz;
ALTER TABLE users ADD CONSTRAINT users_deleted_shape CHECK (deleted_at IS NULL OR (status = 'disabled' AND email IS NULL AND password_hash IS NULL));
DROP INDEX users_username;
CREATE UNIQUE INDEX users_username ON users (tenant_id, username) WHERE deleted_at IS NULL;
