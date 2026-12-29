package api

import (
	"net/http"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// A browser viewer is the console page that watches a device. To the rest of the system it
// is a device with platform "browser": it has its own key, proves it like an app does, and
// takes part in the same signed exchange with the host. It differs in three ways, all kept
// by the server: it belongs to one person, it may only view, and it never connects
// unattended. See docs/adr/0009-browser-viewer.md.

// maxViewers is how many browsers one person may have registered. Registering one more
// retires the oldest.
const maxViewers = 5

type viewer struct {
	ID         uuid.UUID  `json:"id"`
	Name       string     `json:"name"`
	CreatedAt  time.Time  `json:"created_at"`
	LastSeenAt *time.Time `json:"last_seen_at"`
}

func (s *Server) listViewers(q *request) error {
	rows, err := s.db.Query(q.ctx(), `SELECT id, name, created_at, last_seen_at FROM devices
		WHERE tenant_id=$1 AND viewer_user_id=$2 AND revoked_at IS NULL ORDER BY id`, s.tenantID, q.sess.User.ID)
	if err != nil {
		return err
	}
	defer rows.Close()
	items := []viewer{}
	for rows.Next() {
		var v viewer
		if err := rows.Scan(&v.ID, &v.Name, &v.CreatedAt, &v.LastSeenAt); err != nil {
			return err
		}
		items = append(items, v)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"items": items})
}

// registerViewer makes this browser a device of the signed-in person. It asks for nothing
// more than being signed in: the page does it by itself the first time a session is asked
// for, and what the browser may then do is decided per session. The browser shows it holds
// the key later, each time it asks for a device token; a key it does not hold is of no
// use to it.
func (s *Server) registerViewer(q *request) error {
	var body struct {
		Name      string `json:"name"`
		PublicKey string `json:"public_key"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	fields := map[string]string{}
	// The computer it connects to shows this name on its screen. Browsers that are registered keep the name they have.
	name, ok := cleanName(body.Name)
	if !ok || name == "" {
		fields["name"] = "Use 1 to 64 letters, without characters that cannot be seen."
	}
	body.Name = name
	_, raw, err := secure.ParsePublicKey(body.PublicKey)
	if err != nil {
		fields["public_key"] = "Not a valid P-256 public key."
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	me := q.sess.User.ID
	id, now := uuid.Must(uuid.NewV7()), s.now()
	retired := []uuid.UUID{}
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		_, err := tx.Exec(q.ctx(), `INSERT INTO devices (id, tenant_id, name, platform, os_version, agent_version, public_key, key_protection, viewer_user_id)
			VALUES ($1,$2,$3,'browser','',$4,$5,'software',$6)`, id, s.tenantID, body.Name, Version, raw, me)
		if isUnique(err) {
			return errConflict("KEY_ALREADY_ENROLLED", "This browser is already registered.")
		} else if err != nil {
			return err
		}
		// Keep the newest few. The rest stop working at once.
		rows, err := tx.Query(q.ctx(), `UPDATE devices SET revoked_at=$3 WHERE id IN (
			SELECT id FROM devices WHERE tenant_id=$1 AND viewer_user_id=$2 AND revoked_at IS NULL ORDER BY id DESC OFFSET $4) RETURNING id`,
			s.tenantID, me, now, maxViewers)
		if err != nil {
			return err
		}
		for rows.Next() {
			var old uuid.UUID
			if err := rows.Scan(&old); err != nil {
				rows.Close()
				return err
			}
			retired = append(retired, old)
		}
		rows.Close()
		if err := rows.Err(); err != nil {
			return err
		}
		for _, old := range retired {
			if _, err := tx.Exec(q.ctx(), `DELETE FROM device_tokens WHERE device_id=$1`, old); err != nil {
				return err
			}
			if err := s.revokeSessions(q.ctx(), tx, out, "device_revoked", `s.controller_device_id=$2`, old); err != nil {
				return err
			}
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "viewer.registered", DeviceID: &id, DeviceName: body.Name,
			Metadata: map[string]string{"ip": q.ip}}))
	})
	if err != nil {
		return err
	}
	for _, old := range retired {
		s.hub.drop(old)
	}
	return q.json(http.StatusCreated, viewer{ID: id, Name: body.Name, CreatedAt: now})
}

// removeViewer retires one of the caller's own browsers. An owner or admin may retire
// anyone's, and can also do that with DELETE /devices/{id}.
func (s *Server) removeViewer(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	if err := s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		var name string
		err := tx.QueryRow(q.ctx(), `UPDATE devices SET revoked_at=$3 WHERE id=$1 AND tenant_id=$2 AND revoked_at IS NULL
			AND platform='browser' AND (viewer_user_id=$4 OR $5) RETURNING name`,
			id, s.tenantID, s.now(), q.sess.User.ID, seesAllDevices(q.sess.User.Role)).Scan(&name)
		if isNoRows(err) {
			return errNotFound
		} else if err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `DELETE FROM device_tokens WHERE device_id=$1`, id); err != nil {
			return err
		}
		if err := s.revokeSessions(q.ctx(), tx, out, "device_revoked", `s.controller_device_id=$2`, id); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "device.revoked", DeviceID: &id, DeviceName: name}))
	}); err != nil {
		return err
	}
	s.hub.drop(id)
	return q.noContent()
}
