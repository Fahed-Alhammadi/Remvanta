-- RDP and VNC are gone (0.11.0). The computers that were reached that way leave the list, and
-- the sign-ins stored for them are erased. The rows and columns stay: old sessions name these
-- computers, and a backup made before this is restored with them.

-- The ids of the audit lines written here. The log is read in the order of its ids, so they
-- must be version 7 like the server's own, and PostgreSQL 17 cannot make those.
CREATE FUNCTION pg_temp.uuid7() RETURNS uuid LANGUAGE sql VOLATILE AS $$
    SELECT encode(set_bit(set_bit(overlay(uuid_send(gen_random_uuid())
        PLACING substring(int8send(floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint) FROM 3) FROM 1 FOR 6),
        52, 1), 53, 1), 'hex')::uuid
$$;

-- Open sessions first. Nothing carries them any more, and no other part would end them soon.
WITH gone AS (
    UPDATE sessions s SET state = 'REVOKED', event_version = s.event_version + 1, deadline_at = NULL,
        host_lease_expires_at = NULL, controller_lease_expires_at = NULL,
        end_reason = 'device_revoked', end_detail = NULL, ended_at = now()
    FROM devices d WHERE d.id = s.host_device_id AND d.connection <> 'app' AND s.active
    RETURNING s.id, s.tenant_id, s.host_device_id, d.name, s.route, s.connected_at)
INSERT INTO audit_events (id, tenant_id, event, outcome, actor_name, device_id, device_name, session_id, metadata)
SELECT pg_temp.uuid7(), tenant_id, 'session.revoked', 'success', 'server', host_device_id, name, id,
    jsonb_strip_nulls(jsonb_build_object('reason', 'device_revoked', 'route', route,
        'connected_seconds', floor(extract(epoch FROM now() - connected_at))::bigint::text))
FROM gone;

-- An id knows its millisecond only: the lines of the computers must come after those above.
SELECT pg_sleep(0.002);

WITH gone AS (
    UPDATE devices SET revoked_at = now() WHERE connection <> 'app' AND revoked_at IS NULL
    RETURNING id, tenant_id, name, connection)
INSERT INTO audit_events (id, tenant_id, event, outcome, actor_name, device_id, device_name, metadata)
SELECT pg_temp.uuid7(), tenant_id, 'device.revoked', 'success', 'server', id, name,
    jsonb_build_object('reason', 'rdp_vnc_removed', 'connection', connection)
FROM gone;

-- The sign-ins, also of computers that were removed earlier: removing one never erased its own.
UPDATE devices SET gateway_secret = NULL, gateway_options = gateway_options - 'domain' WHERE connection <> 'app';

-- These hold plain hashes of request bodies, and such a body could hold a password. Only a
-- repeat of a call from before the update misses them.
DELETE FROM idempotency_keys;

DROP FUNCTION pg_temp.uuid7();
