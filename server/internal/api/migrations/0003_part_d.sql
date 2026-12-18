-- Part D: settings, step-up, idempotency keys, passkeys, app sign-in.

-- Behaviour and limits are settings changed in the console, one row per section.
CREATE TABLE settings (
    tenant_id  uuid NOT NULL REFERENCES tenants(id),
    section    text NOT NULL CHECK (section IN ('security','relay','retention','backup')),
    value      jsonb NOT NULL,
    revision   integer NOT NULL DEFAULT 1,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, section)
);

-- When the person last proved who they are in this session (sign-in or step-up).
ALTER TABLE web_sessions ADD COLUMN verified_at timestamptz;
UPDATE web_sessions SET verified_at = created_at WHERE NOT mfa_pending;

-- A creation call repeated with the same key gets the first answer again. The stored answer
-- is sealed, because some answers carry a secret that is shown once.
CREATE TABLE idempotency_keys (
    user_id      uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key          text NOT NULL,
    request_hash bytea NOT NULL,
    status       integer,          -- NULL while the first call is still running
    response     bytea,            -- sealed
    etag         text NOT NULL DEFAULT '',
    created_at   timestamptz NOT NULL,
    PRIMARY KEY (user_id, key)
);

CREATE TABLE passkeys (
    id            uuid PRIMARY KEY,
    user_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name          text NOT NULL,
    credential_id bytea NOT NULL UNIQUE,
    credential    jsonb NOT NULL,   -- public key and counters; nothing secret
    created_at    timestamptz NOT NULL,
    last_used_at  timestamptz
);
CREATE INDEX passkeys_user ON passkeys (user_id);

-- The server's half of a passkey ceremony, kept between its two calls. Each works once.
CREATE TABLE webauthn_ceremonies (
    id         uuid PRIMARY KEY,
    user_id    uuid REFERENCES users(id) ON DELETE CASCADE,
    kind       text NOT NULL CHECK (kind IN ('register','sign_in')),
    data       jsonb NOT NULL,
    expires_at timestamptz NOT NULL
);

-- Sign-in of a desktop app through the browser (authorization code with PKCE).
CREATE TABLE app_codes (
    code_hash      bytea PRIMARY KEY,
    user_id        uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    code_challenge text NOT NULL,
    redirect_uri   text NOT NULL,
    app_name       text NOT NULL,
    expires_at     timestamptz NOT NULL
);

-- One row per issued pair of tokens. A refresh makes a new row in the same family and marks
-- the old one used; a used refresh token that shows up again revokes the whole family.
CREATE TABLE app_tokens (
    id                 uuid PRIMARY KEY,
    family_id          uuid NOT NULL,
    user_id            uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    app_name           text NOT NULL,
    access_hash        bytea NOT NULL UNIQUE,
    access_expires_at  timestamptz NOT NULL,
    refresh_hash       bytea NOT NULL UNIQUE,
    refresh_expires_at timestamptz NOT NULL,
    family_expires_at  timestamptz NOT NULL,
    family_created_at  timestamptz NOT NULL,
    created_at         timestamptz NOT NULL,
    used_at            timestamptz,
    revoked_at         timestamptz,
    ip                 text NOT NULL DEFAULT ''
);
CREATE INDEX app_tokens_family ON app_tokens (family_id);
CREATE INDEX app_tokens_user ON app_tokens (user_id);

CREATE INDEX audit_events_occurred ON audit_events (tenant_id, occurred_at);
