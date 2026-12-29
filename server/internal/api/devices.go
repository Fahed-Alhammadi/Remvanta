package api

import (
	"encoding/json"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

type readiness struct {
	Screen  string `json:"screen"`
	Control string `json:"control"`
	Audio   string `json:"audio"`
	Note    string `json:"note,omitempty"`
}

func (r *readiness) valid() bool {
	three := []string{"granted", "denied", "unknown"}
	return r != nil && slices.Contains(three, r.Screen) && slices.Contains(three, r.Control) &&
		slices.Contains(append(three, "unsupported"), r.Audio) && len(r.Note) <= 128
}

type device struct {
	ID               uuid.UUID `json:"id"`
	Name             string    `json:"name"`
	GroupID          uuid.UUID `json:"group_id"`
	Platform         string    `json:"platform"`
	OSVersion        string    `json:"os_version,omitempty"`
	AgentVersion     string    `json:"agent_version,omitempty"`
	Status           string    `json:"status"`
	PublicKey        string    `json:"public_key,omitempty"`
	KeyFingerprint   string    `json:"key_fingerprint,omitempty"`
	VerificationCode string    `json:"verification_code,omitempty"`
	KeyProtection    string    `json:"key_protection,omitempty"`
	// Connection is always "app". Up to 0.10 there were computers reached by RDP or VNC, and a
	// browser tab opened before the update takes a computer without this word for one of them.
	Connection        string `json:"connection"`
	UnattendedEnabled bool   `json:"unattended_enabled"`
	// UnattendedAllowed is the policy's side of it, and ControlFromBrowser whether the app
	// there is new enough for a browser to control it. With all three a group member is
	// let in with nobody asked.
	UnattendedAllowed  bool       `json:"unattended_allowed"`
	ControlFromBrowser bool       `json:"control_from_browser"`
	Capabilities       []string   `json:"capabilities"`
	Readiness          *readiness `json:"readiness,omitempty"`
	LastSeenAt         *time.Time `json:"last_seen_at,omitempty"`
	CreatedAt          time.Time  `json:"created_at"`
	// AppOnly: the app on a PC that the system service shares. Nobody connects to it, and
	// lists and counts leave it out. HandoverFrom is, on the service's device, the app's
	// entry whose place it took.
	AppOnly      bool       `json:"app_only,omitempty"`
	HandoverFrom *uuid.UUID `json:"handover_from,omitempty"`
}

const deviceColumns = `d.id, d.name, d.group_id, d.platform, d.os_version, d.agent_version, d.public_key, COALESCE(d.key_protection, ''),
	d.unattended_enabled, d.capabilities, d.readiness, d.last_seen_at, d.created_at,
	` + deviceBusySQL + `, d.connection,
	COALESCE((SELECT p.unattended_allowed FROM groups g JOIN policies p ON p.id = g.policy_id WHERE g.id = d.group_id), false),
	d.app_only, d.handover_from`

// deviceStatus is worked out from the last heartbeat and from whether the device is
// hosting a session right now.
func deviceStatus(lastSeen *time.Time, r *readiness, busy bool, now time.Time) string {
	if lastSeen == nil || now.Sub(*lastSeen) > offlineAfter {
		return "OFFLINE"
	}
	if busy {
		return "BUSY"
	}
	if r != nil && r.Screen == "denied" {
		return "NEEDS_PERMISSION"
	}
	return "ONLINE"
}

func (s *Server) scanDevice(row pgx.Row) (device, error) {
	var d device
	var key, ready []byte
	var busy bool
	if err := row.Scan(&d.ID, &d.Name, &d.GroupID, &d.Platform, &d.OSVersion, &d.AgentVersion, &key, &d.KeyProtection,
		&d.UnattendedEnabled, &d.Capabilities, &ready, &d.LastSeenAt, &d.CreatedAt, &busy, &d.Connection, &d.UnattendedAllowed, &d.AppOnly, &d.HandoverFrom); err != nil {
		return d, err
	}
	if ready != nil {
		d.Readiness = &readiness{}
		if err := json.Unmarshal(ready, d.Readiness); err != nil {
			return d, err
		}
	}
	if d.Capabilities == nil {
		d.Capabilities = []string{}
	}
	if key != nil {
		d.PublicKey, d.KeyFingerprint, d.VerificationCode = secure.Encode(key), secure.Fingerprint(key), secure.VerificationCode(key)
	}
	d.ControlFromBrowser = versionAtLeast(d.AgentVersion, browserControlSince)
	d.Status = deviceStatus(d.LastSeenAt, d.Readiness, busy, s.now())
	return d, nil
}

// seesAllDevices: owners and admins manage every device. Everyone else sees only the
// devices of groups they are a member of.
func seesAllDevices(role string) bool { return role == "owner" || role == "admin" }

// A computer reached by RDP or VNC can still be there: added by an older image that ran again
// on this database. No app runs on it, so it is no device here.
const deviceVisible = ` AND d.tenant_id=$1 AND d.revoked_at IS NULL AND d.platform <> 'browser' AND d.connection = 'app'
	AND ($2 OR EXISTS (SELECT 1 FROM group_members m WHERE m.group_id = d.group_id AND m.user_id = $3))`

func (s *Server) listDevices(q *request) error {
	after, limit, err := q.page()
	if err != nil {
		return err
	}
	var groupID *uuid.UUID
	if raw := q.r.URL.Query().Get("group_id"); raw != "" {
		id, err := uuid.Parse(raw)
		if err != nil {
			return errField("group_id", "Not a valid id.")
		}
		groupID = &id
	}
	var status *string
	if raw := q.r.URL.Query().Get("status"); raw != "" {
		switch raw {
		case "ONLINE", "OFFLINE", "BUSY", "NEEDS_PERMISSION":
			status = &raw
		default:
			return errField("status", "Not a known status.")
		}
	}
	// The app's own entry on a PC that the service shares is no computer to look for.
	appOnly := q.r.URL.Query().Get("app_only")
	if appOnly != "" && appOnly != "true" && appOnly != "false" {
		return errField("app_only", "Must be true or false.")
	}
	search := q.r.URL.Query().Get("q")
	if len(search) > 128 {
		return errField("q", "At most 128 characters.")
	}
	// The search text is data, never a pattern: escape LIKE's own characters.
	like := "%" + strings.NewReplacer(`\`, `\\`, `%`, `\%`, `_`, `\_`).Replace(search) + "%"
	rows, err := s.db.Query(q.ctx(), `SELECT `+deviceColumns+` FROM devices d WHERE d.id > $4 AND ($5::uuid IS NULL OR d.group_id = $5)
		AND d.name ILIKE $6 AND ($8::text IS NULL OR `+deviceStatusSQL("$9")+` = $8) AND ($10 OR NOT d.app_only)`+deviceVisible+` ORDER BY d.id LIMIT $7`,
		s.tenantID, seesAllDevices(q.sess.User.Role), q.sess.User.ID, after, groupID, like, limit+1, status, s.now().Add(-offlineAfter), appOnly == "true")
	if err != nil {
		return err
	}
	defer rows.Close()
	items := []device{}
	for rows.Next() {
		d, err := s.scanDevice(rows)
		if err != nil {
			return err
		}
		items = append(items, d)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return q.json(http.StatusOK, pageOf(items, limit, func(d device) uuid.UUID { return d.ID }))
}

func (s *Server) visibleDevice(q *request, db querier, id uuid.UUID, lock string) (device, error) {
	d, err := s.scanDevice(db.QueryRow(q.ctx(), `SELECT `+deviceColumns+` FROM devices d WHERE d.id=$4`+deviceVisible+lock,
		s.tenantID, seesAllDevices(q.sess.User.Role), q.sess.User.ID, id))
	if isNoRows(err) {
		return d, errNotFound
	}
	return d, err
}

func (s *Server) getDevice(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	d, err := s.visibleDevice(q, s.db, id, "")
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, d)
}

func (s *Server) updateDevice(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var body struct {
		Name    *string    `json:"name"`
		GroupID *uuid.UUID `json:"group_id"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if body.Name != nil {
		trimmed := strings.TrimSpace(*body.Name)
		if trimmed == "" || len(trimmed) > 128 {
			return errField("name", "Use 1 to 128 characters.")
		}
		body.Name = &trimmed
	}
	var updated device
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		current, err := s.visibleDevice(q, tx, id, " FOR UPDATE OF d")
		if err != nil {
			return err
		}
		meta := map[string]string{}
		if body.GroupID != nil && *body.GroupID != current.GroupID {
			name, err := s.groupExists(q, tx, *body.GroupID)
			if err != nil {
				return errField("group_id", "No such group.")
			}
			// As for a policy: another group can let more people in, with looser rules.
			if err := q.requireRecent(); err != nil {
				return err
			}
			meta["moved_to"] = name
			// Another group means other people and another policy: what runs now ends.
			if err := s.revokeSessions(q.ctx(), tx, out, "policy_changed", `s.host_device_id=$2`, id); err != nil {
				return err
			}
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE devices SET name=COALESCE($2, name), group_id=COALESCE($3, group_id) WHERE id=$1`, id, body.Name, body.GroupID); err != nil {
			return err
		}
		// The app's own entry on a PC that the service shares is always in the PC's group. It is
		// hidden, so nobody could move it.
		if _, err := tx.Exec(q.ctx(), `UPDATE devices a SET group_id=pc.group_id
			FROM devices pc WHERE pc.id=$1 AND a.id=pc.handover_from AND a.app_only AND a.revoked_at IS NULL`, id); err != nil {
			return err
		}
		if updated, err = s.visibleDevice(q, tx, id, ""); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "device.updated", DeviceID: &id, DeviceName: updated.Name, Metadata: meta}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, updated)
}

// readdsItselfSince is the first version whose app offers to add its PC again after it was removed.
const readdsItselfSince = "0.11.0"

// revokeDevice keeps the row for the audit trail but ends the device's key and tokens.
func (s *Server) revokeDevice(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	return s.takeOff(q, id, "device.revoked")
}

// agentLeave is a computer that its own person (or an administrator there) removed from this server. It says so
// itself, so that nobody has to remove it on the web page as well.
func (s *Server) agentLeave(q *request) error {
	// A browser is taken off by its user, on the Account page.
	if q.dev.Platform == "browser" {
		return errForbidden
	}
	return s.takeOff(q, q.dev.ID, "device.left")
}

// takeOff removes a computer from this server, and with a PC the entry of the app on it.
func (s *Server) takeOff(q *request, id uuid.UUID, event string) error {
	var app *uuid.UUID
	if err := s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		if err := s.revokeOne(q, tx, out, id, event); err != nil {
			return err
		}
		// A PC the system service shared: the app on it has an entry of its own.
		var appID uuid.UUID
		var version string
		err := tx.QueryRow(q.ctx(), `SELECT a.id, a.agent_version FROM devices pc JOIN devices a ON a.id=pc.handover_from
			WHERE pc.id=$1 AND a.app_only AND a.revoked_at IS NULL FOR UPDATE OF a`, id).Scan(&appID, &version)
		if isNoRows(err) {
			return nil
		} else if err != nil {
			return err
		}
		// It goes to the PC's group first: a hidden entry left in another one, also a removed
		// one, would keep that group from ever being deleted.
		if _, err := tx.Exec(q.ctx(), `UPDATE devices a SET group_id=pc.group_id FROM devices pc WHERE pc.id=$1 AND a.id=$2`, id, appID); err != nil {
			return err
		}
		// A new app offers to add the PC again, as a new entry, so its old one goes too.
		if !versionOlder(version, readdsItselfSince) {
			app = &appID
			return s.revokeOne(q, tx, out, appID, event)
		}
		// An older one is an ordinary computer again, under the PC's name, and says itself what
		// it can share.
		_, err = tx.Exec(q.ctx(), `UPDATE devices SET app_only=false, name=regexp_replace(name, ' \(app\)$', '') WHERE id=$1`, appID)
		return err
	}); err != nil {
		return err
	}
	s.hub.drop(id)
	if app != nil {
		s.hub.drop(*app)
	}
	return q.noContent()
}

func (s *Server) revokeOne(q *request, tx pgx.Tx, out *outbox, id uuid.UUID, event string) error {
	var name string
	err := tx.QueryRow(q.ctx(), `UPDATE devices SET revoked_at=$3 WHERE id=$1 AND tenant_id=$2 AND revoked_at IS NULL RETURNING name`,
		id, s.tenantID, s.now()).Scan(&name)
	if isNoRows(err) {
		return errNotFound
	} else if err != nil {
		return err
	}
	if _, err := tx.Exec(q.ctx(), `DELETE FROM device_tokens WHERE device_id=$1`, id); err != nil {
		return err
	}
	if err := s.revokeSessions(q.ctx(), tx, out, "device_revoked", `(s.host_device_id=$2 OR s.controller_device_id=$2)`, id); err != nil {
		return err
	}
	return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: event, DeviceID: &id, DeviceName: name}))
}

// ---------------------------------------------------------------- enrollment

func (s *Server) createEnrollment(q *request) error {
	var body struct {
		GroupID uuid.UUID `json:"group_id"`
		Label   string    `json:"label"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if len(body.Label) > 128 {
		return errField("label", "At most 128 characters.")
	}
	// The page adds computers by accepting them. This older way does the same, so it asks for no less. The apps up
	// to 0.10 use it to add the computer they run on, with a sign-in of their own that cannot prove anything.
	if !q.sess.Native {
		if err := q.requireRecent(); err != nil {
			return err
		}
	}
	id, code, expires := uuid.Must(uuid.NewV7()), secure.NewCode(), s.now().Add(enrollmentTTL)
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		group, err := s.groupExists(q, tx, body.GroupID)
		if err != nil {
			return errField("group_id", "No such group.")
		}
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `INSERT INTO enrollment_tokens (id, tenant_id, group_id, label, token_hash, issued_by, expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7)`,
			id, s.tenantID, body.GroupID, body.Label, secure.HashToken(secure.NormalizeCode(code)), q.sess.User.ID, expires); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "enrollment.created", Metadata: map[string]string{"group": group}}))
	})
	if err != nil {
		return err
	}
	// The line a person pastes into the app: where this server is, and the code.
	return q.json(http.StatusCreated, map[string]any{"id": id, "code": code, "expires_at": expires, "join_line": s.ownAddress(q) + "#" + code})
}

// agentHandover gives an enrolled device a code with which another key takes its place: the
// same name and group, a new device, and this one kept as an app only. The app uses it when the
// system service takes over the PC, whose key the service cannot use. Only the device
// itself can ask, and a new code makes an older one of the same device worthless.
func (s *Server) agentHandover(q *request) error {
	// Only a Windows or Linux PC has a service to hand over to. For every other device the
	// key it was added with stays the only way to be that device.
	if q.dev.Platform != "windows" && q.dev.Platform != "linux" {
		return errNotFound
	}
	var appOnly bool
	if err := s.db.QueryRow(q.ctx(), `SELECT app_only FROM devices WHERE id=$1`, q.dev.ID).Scan(&appOnly); err != nil {
		return err
	}
	// The app's own entry on a PC the service already shares has no place to hand over.
	if appOnly {
		return errNotFound
	}
	id, code, expires := uuid.Must(uuid.NewV7()), secure.NewCode(), s.now().Add(enrollmentTTL)
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if _, err := tx.Exec(q.ctx(), `DELETE FROM enrollment_tokens WHERE replaces_device_id=$1 AND used_at IS NULL`, q.dev.ID); err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `INSERT INTO enrollment_tokens (id, tenant_id, group_id, label, token_hash, expires_at, replaces_device_id)
			SELECT $1, d.tenant_id, d.group_id, 'handover', $3, $4, d.id FROM devices d WHERE d.id=$2 AND d.tenant_id=$5 AND d.revoked_at IS NULL`,
			id, q.dev.ID, secure.HashToken(secure.NormalizeCode(code)), expires, s.tenantID); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, auditEntry{Event: "device.handover", Outcome: "success", DeviceID: &q.dev.ID, DeviceName: q.dev.Name,
			Metadata: map[string]string{"ip": q.ip}})
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusCreated, map[string]any{"code": code, "expires_at": expires, "join_line": s.ownAddress(q) + "#" + code})
}

func (s *Server) agentChallenge(q *request) error {
	key := "challenge-ip:" + q.ip
	if wait, blocked := s.limiter.blocked(key, s.now()); blocked {
		return errRateLimited(wait)
	}
	id, nonce, expires := uuid.Must(uuid.NewV7()), secure.RandomBytes(32), s.now().Add(challengeTTL)
	// Old challenges are swept here, so the table cannot grow without bound.
	if _, err := s.db.Exec(q.ctx(), `DELETE FROM challenges WHERE expires_at < $1`, s.now()); err != nil {
		return err
	}
	if _, err := s.db.Exec(q.ctx(), `INSERT INTO challenges (id, nonce, expires_at) VALUES ($1,$2,$3)`, id, nonce, expires); err != nil {
		return err
	}
	return q.json(http.StatusCreated, map[string]any{"challenge_id": id, "nonce": secure.Encode(nonce), "expires_at": expires})
}

// takeChallenge returns a challenge's nonce and deletes it, so it works once.
func (s *Server) takeChallenge(q *request, tx pgx.Tx, id uuid.UUID) ([]byte, bool, error) {
	var nonce []byte
	err := tx.QueryRow(q.ctx(), `DELETE FROM challenges WHERE id=$1 AND expires_at > $2 RETURNING nonce`, id, s.now()).Scan(&nonce)
	if isNoRows(err) {
		return nil, false, nil
	}
	return nonce, err == nil, err
}

var errEnrollment = &apiError{Status: http.StatusBadRequest, Code: "ENROLLMENT_INVALID", Message: "This code is not valid or has expired."}

// agentEnroll redeems a code. The device proves it holds the private key by signing the
// server's nonce together with the code and its public key. Every failure looks the same.
func (s *Server) agentEnroll(q *request) error {
	var body struct {
		ChallengeID   uuid.UUID `json:"challenge_id"`
		Code          string    `json:"enrollment_code"`
		Name          string    `json:"name"`
		Platform      string    `json:"platform"`
		OSVersion     string    `json:"os_version"`
		AgentVersion  string    `json:"agent_version"`
		PublicKey     string    `json:"public_key"`
		KeyProtection string    `json:"key_protection"`
		Proof         string    `json:"proof"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	body.Name = strings.TrimSpace(body.Name)
	fields := map[string]string{}
	if body.Name == "" || len(body.Name) > 128 {
		fields["name"] = "Use 1 to 128 characters."
	}
	if !slices.Contains([]string{"macos", "windows", "linux"}, body.Platform) {
		fields["platform"] = "Not a supported platform."
	}
	if body.KeyProtection != "hardware" && body.KeyProtection != "software" {
		fields["key_protection"] = "Must be hardware or software."
	}
	if body.AgentVersion == "" || len(body.AgentVersion) > 32 || len(body.OSVersion) > 64 {
		fields["agent_version"] = "Not valid."
	}
	pub, raw, err := secure.ParsePublicKey(body.PublicKey)
	if err != nil {
		fields["public_key"] = "Not a valid P-256 public key."
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	key := "enroll-ip:" + q.ip
	if wait, blocked := s.limiter.blocked(key, s.now()); blocked {
		return errRateLimited(wait)
	}

	var created device
	var org string
	var replaced *uuid.UUID
	failed := false
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		nonce, ok, err := s.takeChallenge(q, tx, body.ChallengeID)
		if err != nil {
			return err
		}
		if !ok || !secure.VerifySignature(pub, secure.EnrollMessage(body.Code, nonce, raw), body.Proof) {
			failed = true
			return nil
		}
		// Spend the code. The row lock makes two devices racing for one code safe.
		var tokenID, groupID uuid.UUID
		err = tx.QueryRow(q.ctx(), `UPDATE enrollment_tokens SET used_at=$2 WHERE token_hash=$1 AND tenant_id=$3 AND used_at IS NULL AND expires_at > $2
			RETURNING id, group_id, replaces_device_id`, secure.HashToken(secure.NormalizeCode(body.Code)), s.now(), s.tenantID).Scan(&tokenID, &groupID, &replaced)
		if isNoRows(err) {
			failed = true
			return nil
		} else if err != nil {
			return err
		}
		// A handover: the new key is the PC from now on, with the PC's name and the group
		// it is in now (not the one it was in when the code was made). The device that
		// asked for the code stays as the app on that PC, to connect to other computers:
		// nobody connects to it any more. The same kind of computer only; refused, the
		// code is not spent.
		if replaced != nil {
			err := tx.QueryRow(q.ctx(), `UPDATE devices d SET app_only=true, name=left(d.name, 122) || ' (app)', unattended_enabled=false, capabilities='{}'
				FROM devices was WHERE was.id=d.id AND d.id=$1 AND d.tenant_id=$2 AND d.revoked_at IS NULL AND NOT d.app_only AND d.platform=$3
				RETURNING was.name, d.group_id`, *replaced, s.tenantID, body.Platform).Scan(&body.Name, &groupID)
			if isNoRows(err) {
				return errEnrollment
			} else if err != nil {
				return err
			}
			if err := s.revokeSessions(q.ctx(), tx, out, "device_changed", `s.host_device_id=$2`, *replaced); err != nil {
				return err
			}
		}
		id := uuid.Must(uuid.NewV7())
		created, err = s.scanDevice(tx.QueryRow(q.ctx(), `INSERT INTO devices AS d (id, tenant_id, group_id, name, platform, os_version, agent_version, public_key, key_protection, handover_from)
			VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING `+deviceColumns, id, s.tenantID, groupID, body.Name, body.Platform, body.OSVersion, body.AgentVersion, raw, body.KeyProtection, replaced))
		if isUnique(err) {
			return errConflict("KEY_ALREADY_ENROLLED", "This device is already enrolled.")
		} else if err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE enrollment_tokens SET device_id=$2 WHERE id=$1`, tokenID, id); err != nil {
			return err
		}
		if err := tx.QueryRow(q.ctx(), `SELECT name FROM tenants WHERE id=$1`, s.tenantID).Scan(&org); err != nil {
			return err
		}
		if replaced != nil {
			if err := s.audit(q.ctx(), tx, auditEntry{Event: "device.replaced", Outcome: "success", DeviceID: replaced, DeviceName: created.Name,
				Metadata: map[string]string{"ip": q.ip, "by": id.String()}}); err != nil {
				return err
			}
		}
		return s.audit(q.ctx(), tx, auditEntry{Event: "device.enrolled", Outcome: "success", DeviceID: &id, DeviceName: created.Name,
			Metadata: map[string]string{"ip": q.ip, "platform": body.Platform, "key_protection": body.KeyProtection}})
	})
	if err == errEnrollment {
		err, failed = nil, true
	}
	if err != nil {
		return err
	}
	if failed {
		s.limiter.fail(key, s.now())
		if err := s.audit(q.ctx(), s.db, auditEntry{Event: "device.enrolled", Outcome: "failure", Metadata: map[string]string{"ip": q.ip}}); err != nil {
			return err
		}
		return errEnrollment
	}
	return q.json(http.StatusCreated, map[string]any{"device": created, "organization": org})
}

// agentAuth gives an enrolled device a short-lived token in exchange for a signed nonce.
// A removed device that proves its key is told that it was removed. It is not counted
// against its address: apps up to 0.10 ask again every 30 seconds for ever, which would lock
// out every other computer behind the same address. Nor is a device this server does not know:
// after a restored backup several computers of one home would shut each other out. Nor is a
// challenge that is not there, which proves nothing and guesses nothing.
// The limit only answers failures: a right signature always gets in, or anybody behind the
// same address could keep every computer there from signing in.
func (s *Server) agentAuth(q *request) error {
	var body struct {
		ChallengeID uuid.UUID `json:"challenge_id"`
		DeviceID    uuid.UUID `json:"device_id"`
		Signature   string    `json:"signature"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	token, expires := secure.NewToken(), s.now().Add(deviceTokenTTL)
	ok, removed, wrong, appOnly := false, false, false, false
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		nonce, found, err := s.takeChallenge(q, tx, body.ChallengeID)
		if err != nil || !found {
			return err
		}
		var raw []byte
		var revoked bool
		if err := tx.QueryRow(q.ctx(), `SELECT public_key, revoked_at IS NOT NULL, app_only FROM devices WHERE id=$1 AND tenant_id=$2`, body.DeviceID, s.tenantID).Scan(&raw, &revoked, &appOnly); isNoRows(err) {
			return nil
		} else if err != nil {
			return err
		}
		pub, _, err := secure.ParsePublicKey(secure.Encode(raw))
		if err != nil || !secure.VerifySignature(pub, secure.DeviceAuthMessage(body.DeviceID, nonce), body.Signature) {
			wrong = true
			return nil
		}
		if revoked {
			removed = true
			return nil
		}
		ok = true
		if _, err := tx.Exec(q.ctx(), `DELETE FROM device_tokens WHERE expires_at < $1`, s.now()); err != nil {
			return err
		}
		_, err = tx.Exec(q.ctx(), `INSERT INTO device_tokens (token_hash, device_id, expires_at) VALUES ($1,$2,$3)`, secure.HashToken(token), body.DeviceID, expires)
		return err
	})
	if err != nil {
		return err
	}
	if removed {
		return errDeviceRemoved
	}
	if !ok {
		key := "device-auth-ip:" + q.ip
		if wait, blocked := s.limiter.blocked(key, s.now()); blocked {
			return errRateLimited(wait)
		}
		if wrong {
			s.limiter.fail(key, s.now())
		}
		return errUnauthenticated
	}
	return q.json(http.StatusOK, map[string]any{"token": token, "expires_at": expires, "app_only": appOnly})
}

type deviceAuth struct {
	ID       uuid.UUID
	Name     string
	Platform string
	// The person a browser viewer belongs to. Nil for an app.
	Viewer *uuid.UUID
}

// A browser cannot put a header on a WebSocket request, so it sends the device token as a
// subprotocol: "remvanta.v1" (or the tunnel's) and "bearer.<token>". Nothing else may send it that way.
const (
	signalProtocol = "remvanta.v1"
	tunnelProtocol = "remvanta.tunnel.v1"
	bearerProtocol = "bearer."
)

func deviceTokenOf(r *http.Request) string {
	if token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer "); ok {
		return token
	}
	if r.URL.Path != "/ws/v1" && r.URL.Path != "/ws/v1/tunnel" {
		return ""
	}
	for _, value := range r.Header.Values("Sec-WebSocket-Protocol") {
		for _, name := range strings.Split(value, ",") {
			if token, ok := strings.CutPrefix(strings.TrimSpace(name), bearerProtocol); ok {
				return token
			}
		}
	}
	return ""
}

func (s *Server) loadDevice(q *request) (*deviceAuth, error) {
	token := deviceTokenOf(q.r)
	if token == "" {
		return nil, errUnauthenticated
	}
	var d deviceAuth
	err := s.db.QueryRow(q.ctx(), `SELECT d.id, d.name, d.platform, d.viewer_user_id FROM device_tokens t JOIN devices d ON d.id = t.device_id
		WHERE t.token_hash=$1 AND t.expires_at > $2 AND d.revoked_at IS NULL AND d.tenant_id=$3`, secure.HashToken(token), s.now(), s.tenantID).
		Scan(&d.ID, &d.Name, &d.Platform, &d.Viewer)
	if isNoRows(err) {
		return nil, errUnauthenticated
	}
	return &d, err
}

func (s *Server) agentHeartbeat(q *request) error {
	var body struct {
		AgentVersion      string     `json:"agent_version"`
		OSVersion         string     `json:"os_version"`
		Capabilities      []string   `json:"capabilities"`
		UnattendedEnabled *bool      `json:"unattended_enabled"`
		Readiness         *readiness `json:"readiness"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	// A browser viewer watches. It is never a host, so it has nothing to report.
	if q.dev.Platform == "browser" {
		return errForbidden
	}
	caps, ok := cleanCapabilities(body.Capabilities)
	if !ok || body.Capabilities == nil || body.UnattendedEnabled == nil || !body.Readiness.valid() ||
		body.AgentVersion == "" || len(body.AgentVersion) > 32 || len(body.OSVersion) > 64 {
		return errInvalid("The heartbeat is not valid.", nil)
	}
	ready, err := json.Marshal(body.Readiness)
	if err != nil {
		return err
	}
	now := s.now()
	var busy bool
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		// What becomes of an app's hidden entry when its PC is removed goes by its version, so
		// that one only goes up: an old key must not get it back by saying it is an older app.
		var version string
		var appOnly bool
		if err := tx.QueryRow(q.ctx(), `SELECT agent_version, app_only FROM devices WHERE id=$1 FOR UPDATE`, q.dev.ID).Scan(&version, &appOnly); err != nil {
			return err
		}
		if appOnly && !versionOlder(version, body.AgentVersion) {
			body.AgentVersion = version
		}
		return tx.QueryRow(q.ctx(), `UPDATE devices d SET agent_version=$2, os_version=$3, capabilities=CASE WHEN d.app_only THEN '{}' ELSE $4::text[] END,
			unattended_enabled=$5 AND NOT d.app_only, readiness=$6, last_seen_at=$7 WHERE id=$1
		RETURNING EXISTS (SELECT 1 FROM sessions x WHERE x.host_device_id = d.id AND x.state IN ('AUTHORIZED','NEGOTIATING','CONNECTED','RECONNECTING'))`,
			q.dev.ID, body.AgentVersion, body.OSVersion, caps, *body.UnattendedEnabled, ready, now).Scan(&busy)
	}); err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"status": deviceStatus(&now, body.Readiness, busy, now), "next_heartbeat_seconds": int(heartbeatInterval.Seconds())})
}
