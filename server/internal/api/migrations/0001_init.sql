-- Remvanta schema, part A. Every table carries tenant_id (directly or through its parent) so
-- that a later multi-tenant server needs no schema change. Version 1 has one tenant.

CREATE TABLE tenants (
    id                uuid PRIMARY KEY,
    name              text NOT NULL,
    settings_revision integer NOT NULL DEFAULT 1,
    created_at        timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE users (
    id                  uuid PRIMARY KEY,
    tenant_id           uuid NOT NULL REFERENCES tenants(id),
    username            text NOT NULL,
    email               text,
    display_name        text NOT NULL DEFAULT '',
    role                text NOT NULL CHECK (role IN ('owner','admin','technician','viewer','auditor')),
    status              text NOT NULL CHECK (status IN ('active','invited','disabled')),
    password_hash       text,
    totp_secret         bytea,          -- sealed
    totp_pending_secret bytea,          -- sealed, until confirmed
    totp_last_step      bigint NOT NULL DEFAULT 0,
    invite_token_hash   bytea,
    invite_expires_at   timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    last_active_at      timestamptz
);
CREATE UNIQUE INDEX users_username ON users (tenant_id, username);
CREATE UNIQUE INDEX users_email ON users (tenant_id, lower(email)) WHERE email IS NOT NULL;

CREATE TABLE recovery_codes (
    id        uuid PRIMARY KEY,
    user_id   uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    code_hash bytea NOT NULL,
    used_at   timestamptz
);
CREATE INDEX recovery_codes_user ON recovery_codes (user_id);

CREATE TABLE web_sessions (
    id              uuid PRIMARY KEY,
    user_id         uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash      bytea NOT NULL UNIQUE,
    csrf_token      text NOT NULL,
    mfa_pending     boolean NOT NULL,
    mfa_failures    integer NOT NULL DEFAULT 0,
    created_at      timestamptz NOT NULL DEFAULT now(),
    last_seen_at    timestamptz NOT NULL DEFAULT now(),
    idle_expires_at timestamptz NOT NULL,
    expires_at      timestamptz NOT NULL,
    revoked_at      timestamptz,
    ip              text NOT NULL DEFAULT '',
    user_agent      text NOT NULL DEFAULT ''
);
CREATE INDEX web_sessions_user ON web_sessions (user_id);

CREATE TABLE policies (
    id                         uuid PRIMARY KEY,
    tenant_id                  uuid NOT NULL REFERENCES tenants(id),
    name                       text NOT NULL,
    revision                   integer NOT NULL DEFAULT 1,
    allowed_capabilities       text[] NOT NULL,
    unattended_allowed         boolean NOT NULL DEFAULT false,
    browser_unattended_allowed boolean NOT NULL DEFAULT false,
    max_session_seconds        integer NOT NULL,
    approval_timeout_seconds   integer NOT NULL,
    created_at                 timestamptz NOT NULL DEFAULT now(),
    updated_at                 timestamptz NOT NULL DEFAULT now(),
    CHECK (unattended_allowed OR NOT browser_unattended_allowed)
);
CREATE UNIQUE INDEX policies_name ON policies (tenant_id, lower(name));

CREATE TABLE groups (
    id          uuid PRIMARY KEY,
    tenant_id   uuid NOT NULL REFERENCES tenants(id),
    name        text NOT NULL,
    description text NOT NULL DEFAULT '',
    policy_id   uuid NOT NULL REFERENCES policies(id),
    created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX groups_name ON groups (tenant_id, lower(name));

CREATE TABLE group_members (
    group_id     uuid NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    user_id      uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    capabilities text[] NOT NULL,
    PRIMARY KEY (group_id, user_id)
);
CREATE INDEX group_members_user ON group_members (user_id);

CREATE TABLE devices (
    id                 uuid PRIMARY KEY,
    tenant_id          uuid NOT NULL REFERENCES tenants(id),
    group_id           uuid NOT NULL REFERENCES groups(id),
    name               text NOT NULL,
    platform           text NOT NULL CHECK (platform IN ('macos','windows','linux')),
    os_version         text NOT NULL DEFAULT '',
    agent_version      text NOT NULL DEFAULT '',
    public_key         bytea NOT NULL,
    key_protection     text NOT NULL CHECK (key_protection IN ('hardware','software')),
    capabilities       text[] NOT NULL DEFAULT '{}',
    unattended_enabled boolean NOT NULL DEFAULT false,
    readiness          jsonb,
    last_seen_at       timestamptz,
    revoked_at         timestamptz,
    created_at         timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX devices_group ON devices (tenant_id, group_id) WHERE revoked_at IS NULL;
-- One enrollment per key: a key that is already enrolled cannot be enrolled again.
CREATE UNIQUE INDEX devices_public_key ON devices (public_key) WHERE revoked_at IS NULL;

CREATE TABLE enrollment_tokens (
    id         uuid PRIMARY KEY,
    tenant_id  uuid NOT NULL REFERENCES tenants(id),
    group_id   uuid NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    label      text NOT NULL DEFAULT '',
    token_hash bytea NOT NULL UNIQUE,
    issued_by  uuid NOT NULL REFERENCES users(id),
    expires_at timestamptz NOT NULL,
    used_at    timestamptz,
    device_id  uuid REFERENCES devices(id)
);

-- Nonces for device proofs. A row is deleted when it is used, so each works once.
CREATE TABLE challenges (
    id         uuid PRIMARY KEY,
    nonce      bytea NOT NULL,
    expires_at timestamptz NOT NULL
);

CREATE TABLE device_tokens (
    token_hash bytea PRIMARY KEY,
    device_id  uuid NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    expires_at timestamptz NOT NULL
);
CREATE INDEX device_tokens_device ON device_tokens (device_id);

-- Metadata only. Never frames, keystrokes, clipboard text, file contents, keys, tokens or codes.
CREATE TABLE audit_events (
    id            uuid PRIMARY KEY,           -- UUIDv7, so id order is time order
    tenant_id     uuid NOT NULL REFERENCES tenants(id),
    event         text NOT NULL,
    outcome       text NOT NULL CHECK (outcome IN ('success','failure','denied')),
    occurred_at   timestamptz NOT NULL DEFAULT now(),
    actor_id      uuid,
    actor_name    text NOT NULL DEFAULT '',
    device_id     uuid,
    device_name   text NOT NULL DEFAULT '',
    session_id    uuid,
    metadata      jsonb NOT NULL DEFAULT '{}'
);
CREATE INDEX audit_events_time ON audit_events (tenant_id, id DESC);
CREATE INDEX audit_events_actor ON audit_events (tenant_id, actor_id, id DESC);
