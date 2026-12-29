package api

import (
	"context"
	"crypto/ed25519"
	"crypto/hmac"
	"crypto/sha1"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

const (
	negotiationTimeout = 20 * time.Second
	reconnectTimeout   = 30 * time.Second
	leaseDuration      = 30 * time.Second
	leaseRenewEvery    = 10 * time.Second
	relayCredentialTTL = 10 * time.Minute
	// unattendedProofMaxAge is how old a desktop app's sign-in may be for an unattended
	// request. Signing an app in needs a fresh two-step proof in the browser, so this is
	// "the person proved who they are on this app within the last week".
	unattendedProofMaxAge = 7 * 24 * time.Hour
)

// transitions is the whole state machine. A change that is not listed here cannot happen.
var transitions = map[string][]string{
	"REQUESTED":         {"AWAITING_APPROVAL", "AUTHORIZED", "DECLINED", "EXPIRED", "FAILED", "REVOKED"},
	"AWAITING_APPROVAL": {"AUTHORIZED", "DECLINED", "EXPIRED", "FAILED", "REVOKED"},
	"AUTHORIZED":        {"NEGOTIATING", "ENDED", "EXPIRED", "FAILED", "REVOKED"},
	"NEGOTIATING":       {"CONNECTED", "ENDED", "EXPIRED", "FAILED", "REVOKED"},
	"CONNECTED":         {"RECONNECTING", "ENDED", "FAILED", "REVOKED"},
	"RECONNECTING":      {"CONNECTED", "ENDED", "FAILED", "REVOKED"},
	"ENDED":             {}, "DECLINED": {}, "EXPIRED": {}, "FAILED": {}, "REVOKED": {},
}

func terminal(state string) bool { return len(transitions[state]) == 0 }

// granted reports whether the session has a grant: the endpoints may talk to each other.
func granted(state string) bool {
	return slices.Contains([]string{"AUTHORIZED", "NEGOTIATING", "CONNECTED", "RECONNECTING"}, state)
}

// session is a row of the sessions table plus the names the API shows.
type session struct {
	ID                    uuid.UUID  `json:"id"`
	State                 string     `json:"state"`
	DeviceID              uuid.UUID  `json:"device_id"`
	DeviceName            string     `json:"device_name"`
	ControllerDeviceID    uuid.UUID  `json:"controller_device_id,omitzero"` // none in old sessions with route gateway (RDP and VNC, up to 0.10)
	ControllerDeviceName  string     `json:"controller_device_name"`
	ControllerPlatform    string     `json:"controller_platform"`
	UserID                uuid.UUID  `json:"user_id"`
	UserName              string     `json:"user_name"`
	RequestedCapabilities []string   `json:"requested_capabilities"`
	GrantedCapabilities   []string   `json:"granted_capabilities"`
	Route                 *string    `json:"route,omitempty"`
	EndReason             string     `json:"end_reason,omitempty"`
	EndDetail             string     `json:"end_detail,omitempty"`
	CreatedAt             time.Time  `json:"created_at"`
	AuthorizedAt          *time.Time `json:"authorized_at,omitempty"`
	ConnectedAt           *time.Time `json:"connected_at,omitempty"`
	EndedAt               *time.Time `json:"ended_at,omitempty"`
	// Unattended: nobody at the host answered. The host's own switch and the policy allowed it.
	Unattended bool `json:"unattended"`

	offered         []string
	policyRevision  int
	maxSeconds      int
	version         int64
	grantExpires    *time.Time
	hostLease       *time.Time
	controllerLease *time.Time
	hostConnected   bool
	ctrlConnected   bool
	hostRoute       *string // what this end said last; nil while it is not connected
	ctrlRoute       *string
	UserDisplayName string `json:"user_display_name,omitempty"`
}

const sessionColumns = `s.id, s.state, s.host_device_id, h.name, COALESCE(s.controller_device_id, '00000000-0000-0000-0000-000000000000'), COALESCE(c.name, 'Browser'), s.user_id, u.username, u.display_name,
	s.requested_capabilities, s.granted_capabilities, s.route, s.end_reason, s.created_at, s.authorized_at, s.connected_at, s.ended_at,
	s.offered_capabilities, s.policy_revision, s.max_session_seconds, s.event_version, s.grant_expires_at,
	s.host_lease_expires_at, s.controller_lease_expires_at, s.host_connected, s.controller_connected, s.unattended, COALESCE(c.platform, 'browser'), COALESCE(s.end_detail, ''), s.host_route, s.controller_route`

const sessionFrom = ` FROM sessions s JOIN devices h ON h.id = s.host_device_id LEFT JOIN devices c ON c.id = s.controller_device_id
	JOIN users u ON u.id = s.user_id `

func scanSession(row pgx.Row) (*session, error) {
	var s session
	err := row.Scan(&s.ID, &s.State, &s.DeviceID, &s.DeviceName, &s.ControllerDeviceID, &s.ControllerDeviceName, &s.UserID, &s.UserName, &s.UserDisplayName,
		&s.RequestedCapabilities, &s.GrantedCapabilities, &s.Route, &s.EndReason, &s.CreatedAt, &s.AuthorizedAt, &s.ConnectedAt, &s.EndedAt,
		&s.offered, &s.policyRevision, &s.maxSeconds, &s.version, &s.grantExpires, &s.hostLease, &s.controllerLease, &s.hostConnected, &s.ctrlConnected, &s.Unattended, &s.ControllerPlatform, &s.EndDetail, &s.hostRoute, &s.ctrlRoute)
	return &s, err
}

// lockSession reads a session and locks its row for the rest of the transaction.
func (s *Server) lockSession(ctx context.Context, tx pgx.Tx, id uuid.UUID) (*session, error) {
	sess, err := scanSession(tx.QueryRow(ctx, `SELECT `+sessionColumns+sessionFrom+`WHERE s.id=$1 AND s.tenant_id=$2 FOR UPDATE OF s`, id, s.tenantID))
	if isNoRows(err) {
		return nil, errNotFound
	}
	return sess, err
}

// change is what a transition writes besides the state itself.
type change struct {
	reason   string
	detail   string     // why an endpoint stopped it, in its own word; empty when it gave none
	deadline *time.Time // nil clears the state's timeout
	set      string     // extra "column = $n" assignments, numbered from $8
	args     []any
}

// move is the only place a session's state changes. It refuses a change the state machine
// does not list, raises event_version, and stamps the end time on a terminal state.
func (s *Server) move(ctx context.Context, tx pgx.Tx, sess *session, to string, c change) error {
	if !slices.Contains(transitions[sess.State], to) {
		return errConflict("INVALID_STATE", "The session is not in a state that allows this.")
	}
	now := s.now()
	// $5 is the time of the change and $6 whether the new state is final; $7 is the endpoint's own
	// word for why it stopped; extra assignments from the caller start at $8.
	sql := `UPDATE sessions SET state=$2, event_version=event_version+1, deadline_at=$3, end_reason=$4, end_detail=NULLIF($7::text, ''),
		ended_at = CASE WHEN $6::boolean THEN $5::timestamptz ELSE ended_at END`
	if terminal(to) {
		sql += `, host_lease_expires_at=NULL, controller_lease_expires_at=NULL`
	}
	if c.set != "" {
		sql += `, ` + c.set
	}
	args := append([]any{sess.ID, to, c.deadline, c.reason, now, terminal(to), c.detail}, c.args...)
	if _, err := tx.Exec(ctx, sql+` WHERE id=$1`, args...); err != nil {
		return err
	}
	sess.State, sess.EndReason, sess.EndDetail = to, c.reason, c.detail
	sess.version++
	if terminal(to) {
		sess.EndedAt = &now
	}
	return nil
}

// ---------------------------------------------------------------- messages to endpoints

// outbox collects the messages a transaction wants to send. They go out only after the
// commit, so an endpoint never hears about a change that was rolled back.
type outbox []outMessage

type outMessage struct {
	to        uuid.UUID
	computer  uuid.UUID // the one that is controlled
	typ       string
	sessionID uuid.UUID
	version   int64
	payload   any
}

func (o *outbox) add(to uuid.UUID, typ string, sess *session, payload any) {
	*o = append(*o, outMessage{to: to, computer: sess.DeviceID, typ: typ, sessionID: sess.ID, version: sess.version, payload: payload})
}

func (o *outbox) both(typ string, sess *session, payload any) {
	o.add(sess.DeviceID, typ, sess, payload)
	o.add(sess.ControllerDeviceID, typ, sess, payload)
}

// stateChanged tells both endpoints about the session's new state. A terminal state is sent
// as session.ended, or session.revoked when access was taken away: stop at once.
func (o *outbox) stateChanged(sess *session) {
	switch {
	case sess.State == "REVOKED":
		o.both("session.revoked", sess, map[string]any{"state": sess.State, "reason": sess.EndReason})
	case terminal(sess.State):
		payload := map[string]any{"state": sess.State, "reason": sess.EndReason}
		if sess.EndDetail != "" {
			payload["detail"] = sess.EndDetail
		}
		o.both("session.ended", sess, payload)
	default:
		payload := map[string]any{"state": sess.State}
		if sess.Route != nil {
			payload["route"] = *sess.Route
		}
		o.both("session.state", sess, payload)
	}
}

// person is who controls, as people at the computer read it. Everyone chooses their own name, so the username, which
// they cannot, stands beside it.
func (s *session) person() string {
	if s.UserDisplayName == "" {
		return s.UserName
	}
	return s.UserDisplayName + " (" + s.UserName + ")"
}

// inTx runs fn in a transaction and delivers its messages after the commit. With the message that
// a session has ended goes its tunnel: finish writes that message for every way of ending.
func (s *Server) inTx(ctx context.Context, fn func(pgx.Tx, *outbox) error) error {
	var out outbox
	if err := s.tx(ctx, func(tx pgx.Tx) error {
		out = out[:0]
		return fn(tx, &out)
	}); err != nil {
		return err
	}
	for _, m := range out {
		// A session of an older version by RDP or VNC has no controller to tell.
		if m.to != uuid.Nil {
			s.hub.tell(m.to, m.computer, s.envelope(m.typ, m.sessionID, m.version, m.payload), kept(m.typ))
		}
		if m.typ == "session.ended" || m.typ == "session.revoked" {
			s.tunnels.end(m.sessionID)
		}
	}
	return nil
}

// ---------------------------------------------------------------- the grant

// authorization is the grant both endpoints receive. The server signs the fields that the
// endpoints also sign in their peer binding, so each side can check that the other was
// given the same grant. See docs/security/peer-binding.md.
func (s *Server) authorization(sess *session) map[string]any {
	message := secure.AuthorizationMessage(sess.ID, sess.DeviceID, sess.ControllerDeviceID, sess.GrantedCapabilities,
		uint64(sess.policyRevision), uint64(sess.grantExpires.Unix()))
	return map[string]any{
		"v":                    1,
		"session_id":           sess.ID,
		"host_device_id":       sess.DeviceID,
		"controller_device_id": sess.ControllerDeviceID,
		"capabilities":         sess.GrantedCapabilities,
		"policy_revision":      sess.policyRevision,
		"grant_expires_at":     sess.grantExpires.UTC().Format(time.RFC3339),
		"signature":            secure.Encode(ed25519.Sign(s.signingKey, message)),
	}
}

// userStatement is the server's signed word on who asked for a session: their role, and
// when they last proved a second sign-in step. A host that lets people in with nobody
// there decides from it. See docs/security/peer-binding.md.
func (s *Server) userStatement(ctx context.Context, db querier, sess *session) (map[string]any, error) {
	var role string
	var verified *time.Time
	if err := db.QueryRow(ctx, `SELECT u.role, s.user_verified_at FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.id=$1`, sess.ID).
		Scan(&role, &verified); err != nil {
		return nil, err
	}
	out := map[string]any{"role": role}
	var at uint64
	if verified != nil {
		at = uint64(verified.Unix())
		out["verified_at"] = verified.UTC().Format(time.RFC3339)
	}
	out["signature"] = secure.Encode(ed25519.Sign(s.signingKey, secure.UserStatementMessage(sess.ID, sess.UserID, role, at)))
	return out, nil
}

// browserControlSince is the first version of the app that lets a browser do more than
// watch, and that lets a person in alone without having met their controller before.
const browserControlSince = "0.3.0"

// versionAtLeast compares two versions of the form 1.2.3. What follows a dash is a note
// about the build ("0.3.0-agent" is the test agent of 0.3.0) and is left out. Anything
// else is older.
func versionAtLeast(have, want string) bool {
	parse := func(v string) (out [3]int, ok bool) {
		v, _, _ = strings.Cut(v, "-")
		parts := strings.Split(v, ".")
		if len(parts) != 3 {
			return out, false
		}
		for i, part := range parts {
			n, err := strconv.Atoi(part)
			if err != nil || n < 0 || strconv.Itoa(n) != part {
				return out, false
			}
			out[i] = n
		}
		return out, true
	}
	h, ok := parse(have)
	w, _ := parse(want)
	if !ok {
		return false
	}
	for i := range h {
		if h[i] != w[i] {
			return h[i] > w[i]
		}
	}
	return true
}

// versionOlder says that `have` is surely older than `than`. A build without a release number
// ("dev") counts as new.
func versionOlder(have, than string) bool {
	return versionAtLeast(have, "0.0.0") && !versionAtLeast(have, than)
}

// browserMay lists what a browser may be offered on a host of that version: an app before
// 0.3.0 only lets a browser watch. `browse` is said by an app that has it, from 0.11.0 on.
func browserMay(hostVersion string) []string {
	if !versionAtLeast(hostVersion, browserControlSince) {
		return []string{"view"}
	}
	return []string{"view", "control", "clipboard", "files", "browse", "audio"}
}

// authorizedPayload is session.authorized for one endpoint: the grant, who the peer is and
// which key it must sign with, the endpoint's lease, and how to reach the relay.
func (s *Server) authorizedPayload(ctx context.Context, db querier, sess *session, to uuid.UUID) (map[string]any, error) {
	peerID, role, lease := sess.ControllerDeviceID, "host", sess.hostLease
	if to == sess.ControllerDeviceID {
		peerID, role, lease = sess.DeviceID, "controller", sess.controllerLease
	}
	var name, protection string
	var key []byte
	var platform string
	if err := db.QueryRow(ctx, `SELECT name, public_key, key_protection, platform FROM devices WHERE id=$1`, peerID).Scan(&name, &key, &protection, &platform); err != nil {
		return nil, err
	}
	user := sess.person()
	statement, err := s.userStatement(ctx, db, sess)
	if err != nil {
		return nil, err
	}
	return map[string]any{
		"role":           role,
		"user_statement": statement,
		"authorization":  s.authorization(sess),
		"peer": map[string]any{"device_id": peerID, "name": name, "public_key": secure.Encode(key),
			"key_fingerprint": secure.Fingerprint(key), "verification_code": secure.VerificationCode(key), "key_protection": protection, "platform": platform},
		"user":                map[string]any{"id": sess.UserID, "name": user},
		"unattended":          sess.Unattended,
		"lease_expires_at":    lease.UTC().Format(time.RFC3339),
		"lease_renew_seconds": int(leaseRenewEvery.Seconds()),
		"ice_servers":         s.iceServers(sess, to),
	}, nil
}

// iceServers gives one endpoint short-lived relay credentials in the form coturn's
// use-auth-secret mode checks: the user name starts with the expiry time, and the password
// is the HMAC-SHA1 of the user name with the shared secret.
func (s *Server) iceServers(sess *session, deviceID uuid.UUID) []map[string]any {
	host := s.hub.relayHost(deviceID, sess.DeviceID)
	if host == "" {
		return []map[string]any{}
	}
	username, credential := relayCredentials(s.turnSecret, s.now().Add(relayCredentialTTL), sess.ID.String()+"."+deviceID.String())
	return []map[string]any{
		{"urls": []string{"stun:" + host + ":3478"}},
		{"urls": relayURLs(host, s.cfg.RelayTLS),
			"username": username, "credential": credential, "expires_at": s.now().Add(relayCredentialTTL).UTC().Format(time.RFC3339)},
	}
}

// relayURLs lists the ways to reach the relay, in the order an endpoint should try them.
// The TLS one only works when host is a name the relay's certificate is for.
func relayURLs(host string, tls bool) []string {
	urls := []string{"turn:" + host + ":3478?transport=udp", "turn:" + host + ":3478?transport=tcp"}
	if tls {
		urls = append(urls, "turns:"+host+":5349?transport=tcp")
	}
	return urls
}

func relayCredentials(secret []byte, expires time.Time, label string) (username, credential string) {
	username = strconv.FormatInt(expires.Unix(), 10) + ":" + label
	mac := hmac.New(sha1.New, secret)
	mac.Write([]byte(username))
	return username, base64.StdEncoding.EncodeToString(mac.Sum(nil))
}

// RelayCredentials makes credentials for the "remvanta relay-credentials" command, which the
// image's smoke test uses to prove that coturn accepts what the server issues.
func RelayCredentials(secret []byte, ttl time.Duration) (string, string) {
	return relayCredentials(secret, time.Now().Add(ttl), "check")
}

// ---------------------------------------------------------------- requesting a session

func (s *Server) requestSession(q *request) error {
	var body struct {
		DeviceID     uuid.UUID `json:"device_id"`
		Capabilities []string  `json:"capabilities"`
		// Unattended: true starts with nobody at the host asked, false asks the person there.
		// Left out, the server picks: nobody is asked when that is allowed.
		Unattended *bool `json:"unattended"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	requested, ok := cleanCapabilities(body.Capabilities)
	if !ok || !slices.Contains(requested, "view") {
		return errField("capabilities", "Ask for view, plus any of control, clipboard, files, browse, audio, restart.")
	}
	// The request must come from an enrolled controller app: the user's session says who
	// is asking, the device token says from which installation.
	controller, err := s.loadDevice(q)
	if err != nil {
		return &apiError{Status: http.StatusUnauthorized, Code: "DEVICE_REQUIRED", Message: "Sessions are started from an enrolled Remvanta app."}
	}
	if controller.ID == body.DeviceID {
		return errField("device_id", "A device cannot connect to itself.")
	}
	me := q.sess.User
	// A browser belongs to one person. What it may do follows the same rules as an app,
	// except what the page cannot do (files, sound) and what an older app would refuse.
	browser := controller.Platform == "browser"
	if browser && (controller.Viewer == nil || *controller.Viewer != me.ID) {
		return &apiError{Status: http.StatusUnauthorized, Code: "DEVICE_REQUIRED", Message: "This browser is registered to another person."}
	}

	var created *session
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		// Nobody who is just being disabled or deleted starts a session after theirs were ended.
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		// The host, as this user may see it. A device in a group the user does not belong
		// to gives the same answer as one that does not exist.
		var hostName, groupName, hostVersion string
		var policyID uuid.UUID
		var revision, maxSeconds, approvalSeconds int
		var allowed, hostCaps, memberCaps []string
		var policyUnattended, hostUnattended, unattendedClipboard, appOnly bool
		err := tx.QueryRow(q.ctx(), `SELECT d.name, g.name, p.id, p.revision, p.max_session_seconds, p.approval_timeout_seconds,
				p.allowed_capabilities, d.capabilities, p.unattended_allowed, d.unattended_enabled, p.unattended_clipboard_allowed, d.agent_version, d.app_only,
				(SELECT m.capabilities FROM group_members m WHERE m.group_id = d.group_id AND m.user_id = $3)
			FROM devices d JOIN groups g ON g.id = d.group_id JOIN policies p ON p.id = g.policy_id
			WHERE d.id=$1 AND d.tenant_id=$2 AND d.revoked_at IS NULL AND d.connection = 'app' FOR SHARE OF d, p`, body.DeviceID, s.tenantID, me.ID).
			Scan(&hostName, &groupName, &policyID, &revision, &maxSeconds, &approvalSeconds, &allowed, &hostCaps, &policyUnattended, &hostUnattended, &unattendedClipboard, &hostVersion, &appOnly, &memberCaps)
		if isNoRows(err) {
			return errNotFound
		} else if err != nil {
			return err
		}
		admin := seesAllDevices(me.Role)
		if !admin && memberCaps == nil {
			return errNotFound
		}
		// The app on a PC that the Windows service shares: the PC is another device.
		if appOnly {
			return &apiError{Status: http.StatusForbidden, Code: "DEVICE_APP_ONLY", Message: "This is the app on a computer that the Remvanta service shares. Connect to the computer itself."}
		}
		// The host must be reachable right now: it is the one that asks its person.
		if !s.hub.connected(body.DeviceID) {
			return errConflict("OFFLINE", "Device is offline. Try again when it reconnects.")
		}
		deny := func(code, message string) error {
			if err := s.audit(q.ctx(), s.db, q.auditAs(auditEntry{Event: "session.requested", Outcome: "denied", DeviceID: &body.DeviceID, DeviceName: hostName,
				Metadata: map[string]string{"reason": code}})); err != nil {
				return err
			}
			return &apiError{Status: http.StatusForbidden, Code: code, Message: message}
		}
		// Deny by default: what may be offered is what every rule allows at once.
		offered := []string{}
		for _, name := range requested {
			if !slices.Contains(allowed, name) || !slices.Contains(hostCaps, name) {
				continue
			}
			if !admin && !slices.Contains(memberCaps, name) {
				continue
			}
			if me.Role == "viewer" && name != "view" {
				continue
			}
			if browser && !slices.Contains(browserMay(hostVersion), name) {
				continue
			}
			offered = append(offered, name)
		}
		// The disk is more than a folder for files: it needs that right too, and a fresh proof of who asks.
		if slices.Contains(offered, "browse") {
			// A file put into any folder can be a program that starts at the next sign-in, so this is
			// worth as much as the mouse and keyboard.
			if !slices.Contains(offered, "files") || !slices.Contains(offered, "control") {
				offered = slices.DeleteFunc(offered, func(name string) bool { return name == "browse" })
			} else if err := q.requireRecent(); err != nil {
				return err
			}
		}
		if me.Role == "auditor" || !slices.Contains(offered, "view") {
			return deny("ACCESS_DENIED", "You do not have access to this device.")
		}

		// Since 0.3.0 the app at the host lets a person in alone on the server's signed word
		// of who they are. An older app wants a controller it has met with someone present.
		current := versionAtLeast(hostVersion, browserControlSince)
		if browser && !current && body.Unattended != nil && *body.Unattended {
			return errConflict("UPDATE_REQUIRED", "Update Remvanta on that computer to connect from a browser when nobody is there.")
		}
		// Being in the computer's group is the permission. When nothing is said, nobody is
		// asked if the policy, the computer's own switch and the person's sign-in allow it.
		// A desktop app whose sign-in is too old to vouch for the person is not turned away:
		// the person there is asked, as before. (A browser is asked for its code instead.)
		proven := !q.sess.Native || (q.sess.VerifiedAt != nil && s.now().Sub(*q.sess.VerifiedAt) <= unattendedProofMaxAge)
		unattended := policyUnattended && hostUnattended && me.MFAEnabled && current && proven
		if body.Unattended != nil {
			unattended = *body.Unattended
		}
		// When the person proved a second step, for the statement the host checks.
		var verified *time.Time
		if me.MFAEnabled && q.sess.VerifiedAt != nil {
			at := q.sess.VerifiedAt.Truncate(time.Second)
			verified = &at
		}
		if unattended {
			// Nobody at the host sees its clipboard being read, so the policy may keep it out.
			if !unattendedClipboard {
				offered = slices.DeleteFunc(offered, func(name string) bool { return name == "clipboard" })
			}
			return s.startUnattended(q, tx, out, &created, unattendedRequest{host: body.DeviceID, hostName: hostName, groupName: groupName,
				controller: *controller, policyID: policyID, revision: revision, maxSeconds: maxSeconds, requested: requested, offered: offered,
				policyAllows: policyUnattended, hostAllows: hostUnattended, verified: verified}, deny)
		}

		id, now := uuid.Must(uuid.NewV7()), s.now()
		deadline := now.Add(time.Duration(approvalSeconds) * time.Second)
		_, err = tx.Exec(q.ctx(), `INSERT INTO sessions (id, tenant_id, host_device_id, controller_device_id, user_id, state, requested_capabilities,
				offered_capabilities, policy_id, policy_revision, max_session_seconds, deadline_at, created_at, user_verified_at)
			VALUES ($1,$2,$3,$4,$5,'AWAITING_APPROVAL',$6,$7,$8,$9,$10,$11,$12,$13)`,
			id, s.tenantID, body.DeviceID, controller.ID, me.ID, requested, offered, policyID, revision, maxSeconds, deadline, now, verified)
		if isUnique(err) {
			return errConflict("BUSY", "This device already has a session.")
		} else if err != nil {
			return err
		}
		if created, err = s.lockSession(q.ctx(), tx, id); err != nil {
			return err
		}
		out.add(created.DeviceID, "session.requested", created, s.requestedPayload(created, deadline))
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "session.requested", DeviceID: &created.DeviceID, DeviceName: hostName, SessionID: &id,
			Metadata: map[string]string{"group": groupName, "controller": controller.Name}}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusCreated, created)
}

type unattendedRequest struct {
	host                     uuid.UUID
	hostName, groupName      string
	controller               deviceAuth
	policyID                 uuid.UUID
	revision, maxSeconds     int
	requested, offered       []string
	policyAllows, hostAllows bool
	verified                 *time.Time
}

// startUnattended starts a session that nobody at the host answers. Every one of these
// must hold, and each has its own answer so the person knows what to change:
//   - the policy of the host's group allows unattended access (an admin's decision);
//   - the host itself has its switch on (the decision of whoever sits at that computer:
//     an admin cannot turn it on from here);
//   - the person asking uses two-step sign-in, and proved who they are recently.
//
// Who may ask at all is decided before this: a member of the host's group, an owner or an
// admin. The host checks its own switch again, and from the signed statement that the
// person proved a second step recently. The server cannot talk it out of either.
func (s *Server) startUnattended(q *request, tx pgx.Tx, out *outbox, created **session, r unattendedRequest, deny func(code, message string) error) error {
	me := q.sess.User
	if !r.policyAllows {
		return deny("UNATTENDED_NOT_ALLOWED", "Unattended access is not allowed for this device's group.")
	}
	if !r.hostAllows {
		return deny("UNATTENDED_OFF", "Unattended access is turned off on that computer. Someone there has to turn it on.")
	}
	if !me.MFAEnabled {
		return deny("MFA_REQUIRED", "Set up two-step sign-in before you use unattended access.")
	}
	now := s.now()
	if q.sess.Native {
		if q.sess.VerifiedAt == nil || now.Sub(*q.sess.VerifiedAt) > unattendedProofMaxAge {
			return &apiError{Status: http.StatusForbidden, Code: "STEP_UP_REQUIRED", Message: "Sign in to this app again to use unattended access."}
		}
	} else if err := q.requireRecent(); err != nil {
		return err
	}

	id := uuid.Must(uuid.NewV7())
	deadline, lease := now.Add(negotiationTimeout), now.Add(leaseDuration)
	expires := now.Add(time.Duration(r.maxSeconds) * time.Second).Truncate(time.Second)
	_, err := tx.Exec(q.ctx(), `INSERT INTO sessions (id, tenant_id, host_device_id, controller_device_id, user_id, state, requested_capabilities,
			offered_capabilities, granted_capabilities, policy_id, policy_revision, max_session_seconds, deadline_at, created_at, authorized_at,
			grant_expires_at, host_lease_expires_at, controller_lease_expires_at, unattended, user_verified_at)
		VALUES ($1,$2,$3,$4,$5,'AUTHORIZED',$6,$7,$7,$8,$9,$10,$11,$12,$12,$13,$14,$14,true,$15)`,
		id, s.tenantID, r.host, r.controller.ID, me.ID, r.requested, r.offered, r.policyID, r.revision, r.maxSeconds, deadline, now, expires, lease, r.verified)
	if isUnique(err) {
		return errConflict("BUSY", "This device already has a session.")
	} else if err != nil {
		return err
	}
	sess, err := s.lockSession(q.ctx(), tx, id)
	if err != nil {
		return err
	}
	*created = sess
	for _, to := range []uuid.UUID{sess.DeviceID, sess.ControllerDeviceID} {
		payload, err := s.authorizedPayload(q.ctx(), tx, sess, to)
		if err != nil {
			return err
		}
		out.add(to, "session.authorized", sess, payload)
	}
	return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "session.unattended", DeviceID: &sess.DeviceID, DeviceName: r.hostName, SessionID: &id,
		Metadata: map[string]string{"group": r.groupName, "controller": r.controller.Name, "capabilities": fmt.Sprint(r.offered)}}))
}

// activities are the things a host reports while a session runs, so that they are in the
// audit log. The data itself goes from device to device and never reaches the server: only
// what happened, in which direction, and how much.
var activities = map[string]struct{ capability, event, direction string }{
	"clipboard_to_host":   {"clipboard", "session.clipboard", "to_host"},
	"clipboard_from_host": {"clipboard", "session.clipboard", "from_host"},
	"file_to_host":        {"files", "session.file", "to_host"},
	"file_from_host":      {"files", "session.file", "from_host"},
}

// reportActivity records one use of a granted capability. Only the host reports: it is the
// side that applies the rule, and the side whose data is at stake.
// activityGrace is how long after a connected session ended its host may still report
// something that happened in it.
const activityGrace = 30 * time.Second

func (s *Server) reportActivity(ctx context.Context, device deviceAuth, id uuid.UUID, kind string, bytes int64, files *int64) error {
	activity, known := activities[kind]
	if !known {
		return errInvalid("Unknown activity.", nil)
	}
	return s.inTx(ctx, func(tx pgx.Tx, _ *outbox) error {
		sess, err := s.lockSession(ctx, tx, id)
		if err != nil || sess.roleOf(device.ID) != "host" {
			return errNotYourSession
		}
		// A report can be on its way while the other side ends the session, for example right
		// after the last file arrived. What happened is still recorded, for a short while.
		// The two devices are connected to each other a moment before the server has heard
		// it from both, so a report may also arrive first. Only an authorized session has
		// granted capabilities, which the check below needs.
		live := granted(sess.State)
		justEnded := sess.EndedAt != nil && s.now().Sub(*sess.EndedAt) <= activityGrace
		if !live && !justEnded {
			return errConflict("INVALID_STATE", "This session is not connected.")
		}
		if !slices.Contains(sess.GrantedCapabilities, activity.capability) {
			return errConflict("NOT_GRANTED", "This session was not allowed to do that.")
		}
		metadata := map[string]string{"direction": activity.direction, "bytes": strconv.FormatInt(bytes, 10), "controller": sess.ControllerDeviceName}
		// Many small files at once come as one report, which says how many they are.
		if files != nil && activity.capability == "files" {
			metadata["files"] = strconv.FormatInt(*files, 10)
		}
		return s.audit(ctx, tx, auditEntry{Event: activity.event, Outcome: "success", DeviceID: &sess.DeviceID, DeviceName: sess.DeviceName, SessionID: &sess.ID,
			ActorID: &sess.UserID, ActorName: sess.UserName, Metadata: metadata})
	})
}

// requestedPayload is what the host shows the person at the computer: who is asking, from
// which device, and for what.
func (s *Server) requestedPayload(sess *session, deadline time.Time) map[string]any {
	user := sess.person()
	return map[string]any{
		"user":                   map[string]any{"id": sess.UserID, "name": user},
		"controller":             map[string]any{"device_id": sess.ControllerDeviceID, "name": sess.ControllerDeviceName, "platform": sess.ControllerPlatform},
		"requested_capabilities": sess.offered,
		"expires_at":             deadline.UTC().Format(time.RFC3339),
	}
}

// ---------------------------------------------------------------- reading sessions

// sessionVisible: owners, admins and auditors see every session; others see their own.
func sessionVisible(role string) bool { return role == "owner" || role == "admin" || role == "auditor" }

func (s *Server) listSessions(q *request) error {
	cursor, limit, err := q.page()
	if err != nil {
		return err
	}
	query := q.r.URL.Query()
	args := []any{s.tenantID}
	where := "s.tenant_id=$1"
	add := func(clause string, value any) {
		args = append(args, value)
		where += fmt.Sprintf(" AND "+clause, len(args))
	}
	if !sessionVisible(q.sess.User.Role) {
		add("s.user_id = $%d", q.sess.User.ID)
	}
	for name, clause := range map[string]string{"device_id": "s.host_device_id = $%d", "user_id": "s.user_id = $%d"} {
		if raw := query.Get(name); raw != "" {
			id, err := uuid.Parse(raw)
			if err != nil {
				return errField(name, "Not a valid id.")
			}
			add(clause, id)
		}
	}
	for name, clause := range map[string]string{"from": "s.created_at >= $%d", "to": "s.created_at < $%d"} {
		if raw := query.Get(name); raw != "" {
			t, err := time.Parse(time.RFC3339, raw)
			if err != nil {
				return errField(name, "Not a valid time.")
			}
			add(clause, t)
		}
	}
	if raw := query.Get("state"); raw != "" {
		if _, known := transitions[raw]; !known {
			return errField("state", "Not a session state.")
		}
		add("s.state = $%d", raw)
	}
	if raw := query.Get("route"); raw != "" {
		if raw != "direct" && raw != "relay" && raw != "server" && raw != "gateway" {
			return errField("route", "Must be direct, relay, server or gateway.")
		}
		add("s.route = $%d", raw)
	}
	if raw := query.Get("active"); raw != "" {
		if raw != "true" && raw != "false" {
			return errField("active", "Must be true or false.")
		}
		add("s.active = $%d", raw == "true")
	}
	if cursor != uuid.Nil {
		add("s.id < $%d", cursor)
	}
	args = append(args, limit+1)
	rows, err := s.db.Query(q.ctx(), `SELECT `+sessionColumns+sessionFrom+`WHERE `+where+fmt.Sprintf(" ORDER BY s.id DESC LIMIT $%d", len(args)), args...)
	if err != nil {
		return err
	}
	defer rows.Close()
	items := []*session{}
	for rows.Next() {
		sess, err := scanSession(rows)
		if err != nil {
			return err
		}
		items = append(items, sess)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return q.json(http.StatusOK, pageOf(items, limit, func(x *session) uuid.UUID { return x.ID }))
}

func (s *Server) getSession(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	sess, err := scanSession(s.db.QueryRow(q.ctx(), `SELECT `+sessionColumns+sessionFrom+`WHERE s.id=$1 AND s.tenant_id=$2`, id, s.tenantID))
	if isNoRows(err) || (err == nil && !sessionVisible(q.sess.User.Role) && sess.UserID != q.sess.User.ID) {
		return errNotFound
	} else if err != nil {
		return err
	}
	return q.json(http.StatusOK, sess)
}

// endSession: the person who asked for a session can end it; an owner or admin can end any
// session, which is recorded as a revocation. Ending an ended session changes nothing.
func (s *Server) endSession(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var sess *session
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		var err error
		if sess, err = s.lockSession(q.ctx(), tx, id); err != nil {
			return err
		}
		me := q.sess.User
		own := sess.UserID == me.ID
		if !own && me.Role != "owner" && me.Role != "admin" {
			return errNotFound
		}
		if terminal(sess.State) {
			return nil
		}
		to, reason := "REVOKED", "ended_by_admin"
		if own {
			to, reason = "ENDED", "ended_by_controller"
			if !granted(sess.State) {
				to, reason = "FAILED", "cancelled"
			}
		}
		return s.finish(q.ctx(), tx, out, sess, to, reason, q.auditAs(auditEntry{}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, sess)
}

// finish moves a session to a terminal state, tells both endpoints and writes the audit
// line. Every way a session can end goes through here.
func (s *Server) finish(ctx context.Context, tx pgx.Tx, out *outbox, sess *session, to, reason string, entry auditEntry) error {
	if terminal(sess.State) {
		return nil
	}
	started := sess.ConnectedAt
	// An endpoint's own word for why it stopped comes in the audit entry's metadata.
	detail := entry.Metadata["detail"]
	if err := s.move(ctx, tx, sess, to, change{reason: reason, detail: detail}); err != nil {
		return err
	}
	out.stateChanged(sess)
	entry.Event, entry.DeviceID, entry.DeviceName, entry.SessionID = "session."+map[string]string{
		"ENDED": "ended", "DECLINED": "declined", "EXPIRED": "expired", "FAILED": "failed", "REVOKED": "revoked"}[to], &sess.DeviceID, sess.DeviceName, &sess.ID
	if entry.Outcome == "" {
		entry.Outcome = "success"
	}
	if entry.Metadata == nil {
		entry.Metadata = map[string]string{}
	}
	entry.Metadata["reason"] = reason
	if started != nil {
		entry.Metadata["connected_seconds"] = strconv.Itoa(int(s.now().Sub(*started).Seconds()))
	}
	if sess.Route != nil {
		entry.Metadata["route"] = *sess.Route
	}
	return s.audit(ctx, tx, entry)
}

// revokeSessions ends every live session matching the condition, in the caller's
// transaction. It is how a revoked device, a disabled user or a changed policy takes effect
// on sessions that are already running.
func (s *Server) revokeSessions(ctx context.Context, tx pgx.Tx, out *outbox, reason, condition string, arg any) error {
	rows, err := tx.Query(ctx, `SELECT id FROM sessions s WHERE s.tenant_id=$1 AND s.active AND `+condition+` ORDER BY id FOR UPDATE`, s.tenantID, arg)
	if err != nil {
		return err
	}
	ids, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
	if err != nil {
		return err
	}
	for _, id := range ids {
		sess, err := s.lockSession(ctx, tx, id)
		if err != nil {
			return err
		}
		if err := s.finish(ctx, tx, out, sess, "REVOKED", reason, auditEntry{ActorName: "server"}); err != nil {
			return err
		}
	}
	return nil
}

// ---------------------------------------------------------------- what endpoints do

func (sess *session) roleOf(device uuid.UUID) string {
	switch device {
	case sess.DeviceID:
		return "host"
	case sess.ControllerDeviceID:
		return "controller"
	}
	return ""
}

var errNotYourSession = &apiError{Status: http.StatusNotFound, Code: "NOT_FOUND", Message: "No such session."}

// decide is the answer of the person at the host. Approval can only narrow what was
// offered; the host is the last word on its own screen.
func (s *Server) decide(ctx context.Context, device deviceAuth, id uuid.UUID, approve bool, caps []string) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		sess, err := s.lockSession(ctx, tx, id)
		if err != nil || sess.roleOf(device.ID) != "host" {
			return errNotYourSession
		}
		if sess.State != "AWAITING_APPROVAL" {
			return errConflict("INVALID_STATE", "This request is no longer waiting for an answer.")
		}
		entry := auditEntry{DeviceID: &sess.DeviceID, DeviceName: sess.DeviceName, ActorName: "host"}
		if !approve {
			return s.finish(ctx, tx, out, sess, "DECLINED", "declined_by_host", entry)
		}
		grantedCaps, ok := cleanCapabilities(caps)
		if !ok || !slices.Contains(grantedCaps, "view") {
			return errInvalid("Approve view, plus any of the requested capabilities.", nil)
		}
		for _, name := range grantedCaps {
			if !slices.Contains(sess.offered, name) {
				return errInvalid("A capability that was not requested cannot be approved.", nil)
			}
		}
		now := s.now()
		deadline, lease := now.Add(negotiationTimeout), now.Add(leaseDuration)
		expires := now.Add(time.Duration(sess.maxSeconds) * time.Second).Truncate(time.Second)
		if err := s.move(ctx, tx, sess, "AUTHORIZED", change{deadline: &deadline,
			set:  `granted_capabilities=$8, authorized_at=$9, grant_expires_at=$10, host_lease_expires_at=$11, controller_lease_expires_at=$11`,
			args: []any{grantedCaps, now, expires, lease}}); err != nil {
			return err
		}
		sess.GrantedCapabilities, sess.AuthorizedAt, sess.grantExpires, sess.hostLease, sess.controllerLease = grantedCaps, &now, &expires, &lease, &lease
		for _, to := range []uuid.UUID{sess.DeviceID, sess.ControllerDeviceID} {
			payload, err := s.authorizedPayload(ctx, tx, sess, to)
			if err != nil {
				return err
			}
			out.add(to, "session.authorized", sess, payload)
		}
		entry.Event, entry.Outcome, entry.SessionID = "session.approved", "success", &sess.ID
		entry.Metadata = map[string]string{"capabilities": fmt.Sprint(grantedCaps)}
		return s.audit(ctx, tx, entry)
	})
}

// relay passes a setup message of WebRTC or the tunnel from one endpoint to the other. The server checks
// who is talking and that the session has a grant; it does not read or store the content.
func (s *Server) relay(ctx context.Context, device deviceAuth, id uuid.UUID, typ string, payload any) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		sess, err := s.lockSession(ctx, tx, id)
		if err != nil || sess.roleOf(device.ID) == "" {
			return errNotYourSession
		}
		if !granted(sess.State) {
			return errConflict("INVALID_STATE", "This session is not authorized.")
		}
		if sess.State == "AUTHORIZED" {
			deadline := s.now().Add(negotiationTimeout)
			if err := s.move(ctx, tx, sess, "NEGOTIATING", change{deadline: &deadline}); err != nil {
				return err
			}
			out.stateChanged(sess)
		}
		peer := sess.DeviceID
		if device.ID == sess.DeviceID {
			peer = sess.ControllerDeviceID
		}
		out.add(peer, typ, sess, payload)
		return nil
	})
}

// reportTransport records what an endpoint says about the media connection. The session is
// CONNECTED when both ends say so.
//
// Its route is "server" when the newest report says so. Otherwise WebRTC carries it, and then it is
// "relay" if either end says that: an app says "direct" also when it cannot tell.
func (s *Server) reportTransport(ctx context.Context, device deviceAuth, id uuid.UUID, state, route string) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		sess, err := s.lockSession(ctx, tx, id)
		role := ""
		if err == nil {
			role = sess.roleOf(device.ID)
		}
		if role == "" {
			return errNotYourSession
		}
		if !slices.Contains([]string{"NEGOTIATING", "CONNECTED", "RECONNECTING"}, sess.State) {
			return errConflict("INVALID_STATE", "This session is not connecting.")
		}
		connected := state == "connected"
		var said *string
		if connected {
			said = &route
		}
		peerSaid := sess.hostRoute
		if role == "host" {
			peerSaid = sess.ctrlRoute
			sess.hostConnected, sess.hostRoute = connected, said
		} else {
			sess.ctrlConnected, sess.ctrlRoute = connected, said
		}
		if connected {
			now := route
			if route == "direct" && peerSaid != nil && *peerSaid == "relay" {
				now = "relay"
			}
			sess.Route = &now
		}
		if _, err := tx.Exec(ctx, `UPDATE sessions SET host_connected=$2, controller_connected=$3, route=$4, host_route=$5, controller_route=$6 WHERE id=$1`,
			sess.ID, sess.hostConnected, sess.ctrlConnected, sess.Route, sess.hostRoute, sess.ctrlRoute); err != nil {
			return err
		}
		both := sess.hostConnected && sess.ctrlConnected
		switch {
		case both && sess.State != "CONNECTED":
			first := sess.ConnectedAt == nil
			now := s.now()
			// While connected, the only deadline is the end of the grant.
			if err := s.move(ctx, tx, sess, "CONNECTED", change{deadline: sess.grantExpires, set: `connected_at=COALESCE(connected_at, $8)`, args: []any{now}}); err != nil {
				return err
			}
			out.stateChanged(sess)
			if first {
				return s.audit(ctx, tx, auditEntry{Event: "session.connected", Outcome: "success", DeviceID: &sess.DeviceID, DeviceName: sess.DeviceName,
					SessionID: &sess.ID, ActorID: &sess.UserID, ActorName: sess.UserName, Metadata: map[string]string{"route": *sess.Route}})
			}
		case !connected && sess.State == "CONNECTED":
			deadline := s.now().Add(reconnectTimeout)
			if err := s.move(ctx, tx, sess, "RECONNECTING", change{deadline: &deadline}); err != nil {
				return err
			}
			out.stateChanged(sess)
		}
		return nil
	})
}

// renewLease extends one endpoint's lease. An endpoint that cannot renew must stop on its
// own when the lease runs out; that is what makes a revocation hold even if the message
// about it never arrives.
func (s *Server) renewLease(ctx context.Context, device deviceAuth, id uuid.UUID) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		sess, err := s.lockSession(ctx, tx, id)
		role := ""
		if err == nil {
			role = sess.roleOf(device.ID)
		}
		if role == "" {
			return errNotYourSession
		}
		if !granted(sess.State) {
			return errConflict("INVALID_STATE", "This session has ended.")
		}
		lease := s.now().Add(leaseDuration)
		if lease.After(*sess.grantExpires) {
			lease = *sess.grantExpires
		}
		column := "host_lease_expires_at"
		if role == "controller" {
			column = "controller_lease_expires_at"
		}
		if _, err := tx.Exec(ctx, `UPDATE sessions SET `+column+`=$2 WHERE id=$1`, sess.ID, lease); err != nil {
			return err
		}
		if role == "controller" {
			s.hub.goesOn(sess.ID) // its page is there
		}
		out.add(device.ID, "lease.renewed", sess, map[string]any{"lease_expires_at": lease.UTC().Format(time.RFC3339), "lease_renew_seconds": int(leaseRenewEvery.Seconds())})
		return nil
	})
}

// endDetails is what an endpoint may say about why it stopped a session. Anything else is
// kept as "unknown": the word is shown to people and must never be free text from a device.
var endDetails = []string{"lease_expired", "peer_unverified", "unattended_refused", "connection_failed", "connection_lost",
	"permission_missing", "capture_failed", "app_closed", "unenrolled", "unattended_off", "unknown"}

// endDetail reads the optional {"detail": "..."} of a session.end message. A missing or
// empty one means a person pressed Stop. It never fails: an app from before details
// existed sends nothing, and a broken one must still be able to end its session.
func endDetail(payload json.RawMessage) string {
	if len(payload) == 0 || string(payload) == "null" {
		return ""
	}
	var p struct {
		Detail *json.RawMessage `json:"detail"`
	}
	if json.Unmarshal(payload, &p) != nil {
		return "unknown"
	}
	if p.Detail == nil {
		return ""
	}
	var word string
	if json.Unmarshal(*p.Detail, &word) != nil {
		return "unknown"
	}
	if word == "" || slices.Contains(endDetails, word) {
		return word
	}
	return "unknown"
}

// endByEndpoint is the Stop button on either side, and an endpoint stopping on its own.
func (s *Server) endByEndpoint(ctx context.Context, device deviceAuth, id uuid.UUID, detail string) error {
	return s.endIf(ctx, device, id, detail, func() bool { return true })
}

// endIf is endByEndpoint when `still` holds while the session's row is locked.
func (s *Server) endIf(ctx context.Context, device deviceAuth, id uuid.UUID, detail string, still func() bool) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		sess, err := s.lockSession(ctx, tx, id)
		if err == nil && !still() {
			return nil
		}
		role := ""
		if err == nil {
			role = sess.roleOf(device.ID)
		}
		if role == "" {
			return errNotYourSession
		}
		to, reason := "ENDED", "ended_by_"+role
		if !granted(sess.State) {
			to, reason = "FAILED", "cancelled"
			if role == "host" {
				to, reason = "DECLINED", "declined_by_host"
			}
		}
		entry := auditEntry{ActorName: role}
		// Before a grant this is a refusal or a cancellation, which needs no explaining.
		if to == "ENDED" && detail != "" {
			entry.Metadata = map[string]string{"detail": detail}
		}
		return s.finish(ctx, tx, out, sess, to, reason, entry)
	})
}

// resync sends a device what it needs to know after it connects or reconnects: requests
// still waiting for its answer, and the grants of sessions it is part of.
func (s *Server) resync(ctx context.Context, device uuid.UUID, window string) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		rows, err := tx.Query(ctx, `SELECT id FROM sessions s WHERE s.tenant_id=$1 AND s.active AND (s.host_device_id=$2 OR s.controller_device_id=$2) ORDER BY id`, s.tenantID, device)
		if err != nil {
			return err
		}
		ids, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
		if err != nil {
			return err
		}
		for _, id := range ids {
			sess, err := s.lockSession(ctx, tx, id)
			if err != nil {
				return err
			}
			// What a browser does in another window is no news for this one.
			if window != "" && sess.DeviceID.String() != window {
				continue
			}
			switch {
			case sess.State == "AWAITING_APPROVAL" && device == sess.DeviceID:
				var deadline time.Time
				if err := tx.QueryRow(ctx, `SELECT deadline_at FROM sessions WHERE id=$1`, id).Scan(&deadline); err != nil {
					return err
				}
				out.add(device, "session.requested", sess, s.requestedPayload(sess, deadline))
			case granted(sess.State):
				payload, err := s.authorizedPayload(ctx, tx, sess, device)
				if err != nil {
					return err
				}
				out.add(device, "session.authorized", sess, payload)
				out.add(device, "session.state", sess, map[string]any{"state": sess.State})
			}
		}
		return nil
	})
}

// ---------------------------------------------------------------- timers

// cutEnded cuts the tunnels of sessions that are over. Their end does that itself, except when the
// answer to its commit was lost: then the session has ended and the server does not know it.
func (s *Server) cutEnded(ctx context.Context) error {
	open := s.tunnels.sessions()
	if len(open) == 0 {
		return nil
	}
	rows, err := s.db.Query(ctx, `SELECT id FROM sessions WHERE id = ANY($1) AND NOT active`, open)
	if err != nil {
		return err
	}
	ended, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
	if err != nil {
		return err
	}
	for _, id := range ended {
		s.tunnels.end(id)
	}
	return nil
}

// sweep applies every timeout that has passed. It runs once a second; each session is
// handled in its own transaction, so one failure does not hold up the rest.
func (s *Server) sweep(ctx context.Context) error {
	s.hub.tidy(time.Now())
	if err := s.cutEnded(ctx); err != nil {
		return err
	}
	s.endClosed(ctx)
	now := s.now()
	rows, err := s.db.Query(ctx, `SELECT id FROM sessions WHERE tenant_id=$1 AND active AND (deadline_at <= $2 OR grant_expires_at <= $2
		OR host_lease_expires_at <= $2 OR controller_lease_expires_at <= $2) ORDER BY id LIMIT 500`, s.tenantID, now)
	if err != nil {
		return err
	}
	ids, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
	if err != nil {
		return err
	}
	for _, id := range ids {
		err := s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
			sess, err := s.lockSession(ctx, tx, id)
			if err != nil || terminal(sess.State) {
				return err
			}
			var deadline *time.Time
			if err := tx.QueryRow(ctx, `SELECT deadline_at FROM sessions WHERE id=$1`, id).Scan(&deadline); err != nil {
				return err
			}
			passed := func(t *time.Time) bool { return t != nil && !t.After(now) }
			entry := auditEntry{ActorName: "server"}
			switch {
			case passed(sess.grantExpires):
				return s.finish(ctx, tx, out, sess, "ENDED", "max_duration", entry)
			case passed(sess.hostLease) || passed(sess.controllerLease):
				return s.finish(ctx, tx, out, sess, "FAILED", "lease_expired", entry)
			case !passed(deadline):
				return nil
			case sess.State == "AWAITING_APPROVAL" || sess.State == "REQUESTED":
				return s.finish(ctx, tx, out, sess, "EXPIRED", "approval_timeout", entry)
			case sess.State == "AUTHORIZED":
				return s.finish(ctx, tx, out, sess, "EXPIRED", "negotiation_timeout", entry)
			case sess.State == "NEGOTIATING":
				return s.finish(ctx, tx, out, sess, "FAILED", "negotiation_timeout", entry)
			case sess.State == "RECONNECTING":
				return s.finish(ctx, tx, out, sess, "FAILED", "reconnect_timeout", entry)
			}
			return nil
		})
		if err != nil {
			s.log.Error("session timer failed", "session_id", id, "error", err.Error())
		}
	}
	return nil
}

// Run does the server's background work until ctx ends.
func (s *Server) Run(ctx context.Context) {
	ticker := time.NewTicker(time.Second)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			if err := s.sweep(ctx); err != nil && ctx.Err() == nil {
				s.log.Error("session timers failed", "error", err.Error())
			}
			// Upkeep once an hour, the first time a minute after start.
			if now := s.now(); s.lastKeep.IsZero() {
				s.lastKeep = now.Add(time.Minute - time.Hour)
			} else if now.Sub(s.lastKeep) >= time.Hour {
				s.lastKeep = now
				if err := s.maintain(ctx); err != nil && ctx.Err() == nil {
					s.log.Error("upkeep failed", "error", err.Error())
				}
			}
		}
	}
}
