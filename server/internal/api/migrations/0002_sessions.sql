-- Sessions, part B. A session row is the single source of truth for its state; every change
-- is a compare-and-set inside a transaction and raises event_version.

CREATE TABLE sessions (
    id                          uuid PRIMARY KEY,
    tenant_id                   uuid NOT NULL REFERENCES tenants(id),
    host_device_id              uuid NOT NULL REFERENCES devices(id),
    controller_device_id        uuid NOT NULL REFERENCES devices(id),
    user_id                     uuid NOT NULL REFERENCES users(id),
    state                       text NOT NULL CHECK (state IN ('REQUESTED','AWAITING_APPROVAL','AUTHORIZED','NEGOTIATING',
                                    'CONNECTED','RECONNECTING','ENDED','DECLINED','EXPIRED','FAILED','REVOKED')),
    active                      boolean GENERATED ALWAYS AS (state IN ('REQUESTED','AWAITING_APPROVAL','AUTHORIZED',
                                    'NEGOTIATING','CONNECTED','RECONNECTING')) STORED,
    requested_capabilities      text[] NOT NULL,
    offered_capabilities        text[] NOT NULL,   -- the most the host may grant: request, policy, membership and host support combined
    granted_capabilities        text[] NOT NULL DEFAULT '{}',
    policy_id                   uuid NOT NULL REFERENCES policies(id),
    policy_revision             integer NOT NULL,
    max_session_seconds         integer NOT NULL,
    event_version               bigint NOT NULL DEFAULT 1,
    deadline_at                 timestamptz,       -- when the current state times out
    grant_expires_at            timestamptz,
    host_lease_expires_at       timestamptz,
    controller_lease_expires_at timestamptz,
    host_connected              boolean NOT NULL DEFAULT false,
    controller_connected        boolean NOT NULL DEFAULT false,
    route                       text CHECK (route IN ('direct','relay')),
    end_reason                  text NOT NULL DEFAULT '',
    created_at                  timestamptz NOT NULL,
    authorized_at               timestamptz,
    connected_at                timestamptz,
    ended_at                    timestamptz,
    CHECK (host_device_id <> controller_device_id)
);
-- One live session per host: the reservation that makes a second request "busy".
CREATE UNIQUE INDEX sessions_one_per_host ON sessions (host_device_id) WHERE active;
CREATE INDEX sessions_active ON sessions (tenant_id) WHERE active;
CREATE INDEX sessions_list ON sessions (tenant_id, id DESC);
CREATE INDEX sessions_by_device ON sessions (host_device_id, id DESC);
CREATE INDEX sessions_by_user ON sessions (user_id, id DESC);
