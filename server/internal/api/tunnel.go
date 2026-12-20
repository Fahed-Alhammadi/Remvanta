package api

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/netip"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/coder/websocket"
	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/guac"
)

// A session with a computer reached by RDP or VNC has no second endpoint of ours. The
// browser opens one WebSocket to this server (the tunnel); the server connects to guacd,
// tells it where to go and how to sign in, and then carries the Guacamole protocol between
// the two. The browser never learns the address's sign-in, and can send only what its
// session was granted: guacd is told the same limits, and the server enforces them again.

const (
	// gatewayOpenTimeout is how long a browser has to open the tunnel of a session it asked for.
	gatewayOpenTimeout = negotiationTimeout
	// gatewayConnectTimeout is how long the computer has to show its first picture.
	gatewayConnectTimeout = 60 * time.Second
	// gatewayReachTimeout is how long each of the computer's addresses has to answer at all.
	gatewayReachTimeout = 5 * time.Second
	// gatewayMaxMessage is the largest message a browser may send: a piece of clipboard text.
	gatewayMaxMessage = 1 << 20
	tunnelProtocol    = "guacamole"
)

// tunnels remembers what belongs to running gateway sessions and lives only in memory: a
// sign-in typed for one connection, and how to stop the tunnel that carries a session.
type tunnels struct {
	mu   sync.Mutex
	held map[uuid.UUID]gatewaySecret
	open map[uuid.UUID]context.CancelFunc
}

func newTunnels() *tunnels {
	return &tunnels{held: map[uuid.UUID]gatewaySecret{}, open: map[uuid.UUID]context.CancelFunc{}}
}

// hold keeps a typed sign-in until the session's tunnel takes it, or the session ends.
func (t *tunnels) hold(id uuid.UUID, secret gatewaySecret) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.held[id] = secret
}

// claim makes the caller the one tunnel of a session and hands it the typed sign-in, if
// there was one. It fails when the session already has a tunnel.
func (t *tunnels) claim(id uuid.UUID, stop context.CancelFunc) (typed *gatewaySecret, ok bool) {
	t.mu.Lock()
	defer t.mu.Unlock()
	if _, taken := t.open[id]; taken {
		return nil, false
	}
	t.open[id] = stop
	if secret, held := t.held[id]; held {
		typed = &secret
		delete(t.held, id)
	}
	return typed, true
}

// end stops a session's tunnel and forgets its sign-in. It is called whenever a session ends.
func (t *tunnels) end(id uuid.UUID) {
	t.mu.Lock()
	stop := t.open[id]
	delete(t.open, id)
	delete(t.held, id)
	t.mu.Unlock()
	if stop != nil {
		stop()
	}
}

func (t *tunnels) carrying(id uuid.UUID) bool {
	t.mu.Lock()
	defer t.mu.Unlock()
	_, open := t.open[id]
	return open
}

// ---------------------------------------------------------------- asking for a session

// requestGateway starts a session with a computer reached by RDP or VNC. Nobody at that
// computer is asked, so the rules are those of unattended access: the policy of the
// computer's group must allow it, and the person must use two-step sign-in and have proved
// who they are recently. The session is created AUTHORIZED; the browser then opens its tunnel.
func (s *Server) requestGateway(q *request, deviceID uuid.UUID, requested []string, typed *gatewaySecret) error {
	me := q.sess.User
	var created *session
	err := s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		var name, groupName, connection string
		var policyID uuid.UUID
		var revision, maxSeconds int
		var allowed, deviceCaps, memberCaps []string
		var policyUnattended, unattendedClipboard, stored bool
		err := tx.QueryRow(q.ctx(), `SELECT d.name, g.name, d.connection, p.id, p.revision, p.max_session_seconds, p.allowed_capabilities,
				d.capabilities, p.unattended_allowed, p.unattended_clipboard_allowed, d.gateway_secret IS NOT NULL,
				(SELECT m.capabilities FROM group_members m WHERE m.group_id = d.group_id AND m.user_id = $3)
			FROM devices d JOIN groups g ON g.id = d.group_id JOIN policies p ON p.id = g.policy_id
			WHERE d.id=$1 AND d.tenant_id=$2 AND d.revoked_at IS NULL AND d.connection <> 'app' FOR SHARE OF d, p`, deviceID, s.tenantID, me.ID).
			Scan(&name, &groupName, &connection, &policyID, &revision, &maxSeconds, &allowed, &deviceCaps, &policyUnattended, &unattendedClipboard, &stored, &memberCaps)
		if isNoRows(err) {
			return errNotFound
		} else if err != nil {
			return err
		}
		admin := seesAllDevices(me.Role)
		if !admin && memberCaps == nil {
			return errNotFound
		}
		deny := func(code, message string) error {
			if err := s.audit(q.ctx(), s.db, q.auditAs(auditEntry{Event: "session.requested", Outcome: "denied", DeviceID: &deviceID, DeviceName: name,
				Metadata: map[string]string{"reason": code}})); err != nil {
				return err
			}
			return &apiError{Status: http.StatusForbidden, Code: code, Message: message}
		}
		// Deny by default: what is granted is what every rule allows at once.
		offered := []string{}
		for _, capability := range requested {
			switch {
			case !slices.Contains(allowed, capability) || !slices.Contains(deviceCaps, capability):
			case !admin && !slices.Contains(memberCaps, capability):
			case me.Role == "viewer" && capability != "view":
			case capability == "clipboard" && !unattendedClipboard:
			default:
				offered = append(offered, capability)
			}
		}
		if me.Role == "auditor" || !slices.Contains(offered, "view") {
			return deny("ACCESS_DENIED", "You do not have access to this device.")
		}
		if !policyUnattended {
			return deny("UNATTENDED_NOT_ALLOWED", "Nobody at this computer is asked, so its group's policy must allow unattended access. It does not.")
		}
		if !me.MFAEnabled {
			return deny("MFA_REQUIRED", "Set up two-step sign-in before you connect to this computer.")
		}
		if err := q.requireRecent(); err != nil {
			return err
		}
		if stored && typed != nil {
			return errField("credentials", "This computer's sign-in is stored on the server.")
		}
		if !stored && typed == nil {
			return errConflict("CREDENTIALS_REQUIRED", "Give the user name and password for this computer.")
		}

		id, now := uuid.Must(uuid.NewV7()), s.now()
		expires := now.Add(time.Duration(maxSeconds) * time.Second).Truncate(time.Second)
		_, err = tx.Exec(q.ctx(), `INSERT INTO sessions (id, tenant_id, host_device_id, user_id, state, requested_capabilities,
				offered_capabilities, granted_capabilities, policy_id, policy_revision, max_session_seconds, deadline_at, created_at, authorized_at,
				grant_expires_at, unattended, route)
			VALUES ($1,$2,$3,$4,'AUTHORIZED',$5,$6,$6,$7,$8,$9,$10,$11,$11,$12,true,'gateway')`,
			id, s.tenantID, deviceID, me.ID, requested, offered, policyID, revision, maxSeconds, now.Add(gatewayOpenTimeout), now, expires)
		if isUnique(err) {
			return errConflict("BUSY", "Someone is already connected to this computer.")
		} else if err != nil {
			return err
		}
		if created, err = s.lockSession(q.ctx(), tx, id); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "session.gateway", DeviceID: &deviceID, DeviceName: name, SessionID: &id,
			Metadata: map[string]string{"group": groupName, "connection": connection, "capabilities": fmt.Sprint(offered)}}))
	})
	if err != nil {
		return err
	}
	if typed != nil {
		s.tunnels.hold(created.ID, *typed)
	}
	return q.json(http.StatusCreated, created)
}

// ---------------------------------------------------------------- the tunnel

// tunnelEnd is how a tunnel's session ends.
type tunnelEnd struct{ to, reason, detail string }

// gatewayTunnel serves GET /ws/v1/gateway/{id}: the WebSocket of a gateway session. Only
// the person who asked for the session may open it, once, and only while it waits.
func (s *Server) gatewayTunnel(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	sess, err := scanSession(s.db.QueryRow(q.ctx(), `SELECT `+sessionColumns+sessionFrom+`WHERE s.id=$1 AND s.tenant_id=$2`, id, s.tenantID))
	if isNoRows(err) || (err == nil && (q.sess.Native || sess.UserID != q.sess.User.ID || sess.Route == nil || *sess.Route != "gateway")) {
		return errNotFound
	} else if err != nil {
		return err
	}
	busy := errConflict("INVALID_STATE", "This session is not waiting for its connection.")
	if sess.State != "AUTHORIZED" {
		return busy
	}
	ctx, cancel := context.WithCancel(context.WithoutCancel(q.ctx()))
	defer cancel()
	typed, ok := s.tunnels.claim(id, cancel)
	if !ok {
		return busy
	}
	defer s.tunnels.end(id)
	// The session can have ended between the look above and the claim. From here on an end
	// cuts this tunnel, so one more look closes that gap.
	var state string
	if err := s.db.QueryRow(q.ctx(), `SELECT state FROM sessions WHERE id=$1`, id).Scan(&state); err != nil {
		return err
	} else if state != "AUTHORIZED" {
		return busy
	}

	ws, err := websocket.Accept(q.w, q.r, &websocket.AcceptOptions{Subprotocols: []string{tunnelProtocol}})
	if err != nil {
		// Accept has already answered. The session is of no use to anyone now.
		s.finishTunnel(sess, tunnelEnd{"FAILED", "connection_failed", "gateway_failed"})
		return nil
	}
	defer ws.CloseNow() //nolint:errcheck
	ws.SetReadLimit(gatewayMaxMessage)
	// The browser had a short time to get here. The computer gets longer to answer.
	if _, err := s.db.Exec(ctx, `UPDATE sessions SET deadline_at=$2 WHERE id=$1 AND state='AUTHORIZED'`, id, s.now().Add(gatewayConnectTimeout)); err != nil {
		s.log.Error("gateway deadline", "session_id", id, "error", err.Error())
	}
	size := func(name string, low, high, standard int) int {
		n, err := strconv.Atoi(q.r.URL.Query().Get(name))
		if err != nil {
			return standard
		}
		return min(max(n, low), high)
	}
	end := s.carry(ctx, ws, sess, typed, size("width", 320, 8192, 1280), size("height", 240, 8192, 720), size("dpi", 48, 384, 96))
	s.finishTunnel(sess, end)
	ws.Close(websocket.StatusNormalClosure, "") //nolint:errcheck
	return nil
}

// carry connects to the computer through guacd and passes the protocol both ways until
// one side stops. It returns how the session ended.
func (s *Server) carry(ctx context.Context, ws *websocket.Conn, sess *session, typed *gatewaySecret, width, height, dpi int) tunnelEnd {
	say := func(raw string) error { return ws.Write(ctx, websocket.MessageText, []byte(raw)) }
	// A failure is told to the browser in the protocol's own way, so its page can show it.
	fail := func(detail, message string, code int) tunnelEnd {
		say(guac.Encode("error", message, strconv.Itoa(code))) //nolint:errcheck
		return tunnelEnd{"FAILED", "connection_failed", detail}
	}
	const serverError, notFound = 0x0200, 0x0207
	// The tunnel names itself first: the browser's Guacamole client waits for that.
	if err := say(guac.Encode("", sess.ID.String())); err != nil {
		return tunnelEnd{"ENDED", "ended_by_controller", ""}
	}
	target, stored, err := s.gatewayTarget(ctx, s.db, sess.DeviceID)
	if err != nil {
		return fail("gateway_failed", "This computer is no longer set up on the server.", serverError)
	}
	if !stored && typed != nil {
		target.Username, target.Password = typed.Username, typed.Password
	}
	// What a name points to can change after it was saved, so the address is checked now.
	addrs, err := checkAddress(ctx, target.Host, ownAddresses())
	if err != nil {
		s.log.Warn("gateway address refused", "session_id", sess.ID, "error", err.Error())
		return fail("unreachable", "The computer's address cannot be found or may not be used.", notFound)
	}
	// guacd gets the address that was checked, not the name, so that it cannot look the name
	// up again and be told something else. Only when the computer's certificate is checked
	// does it need the name, to compare it with the certificate.
	// guacd calls a computer that is switched off a refused sign-in, so the server finds out
	// itself whether it answers at all.
	answered, err := s.reach(ctx, addrs, target.Port)
	if err != nil {
		return fail("unreachable", "The computer did not answer.", notFound)
	}
	if target.Protocol == "vnc" || target.IgnoreCertificate {
		target.Host = answered.String()
	}
	// A VNC server gives guacd no reason when it turns a password down: guacd only says that
	// it could not connect. The computer has just answered, so it is the sign-in.
	// That holds only for "could not connect" before the first picture, not for a computer
	// that is too slow or that drops a running session.
	vnc := target.Protocol == "vnc"
	named := func(code int, connected bool) string {
		if vnc && !connected && (code == 0x0207 || code == 0x0208) {
			return "sign_in_refused"
		}
		return guac.Detail(code)
	}
	control, clipboard := slices.Contains(sess.GrantedCapabilities, "control"), slices.Contains(sess.GrantedCapabilities, "clipboard")
	target.ReadOnly, target.NoClipboard = !control, !clipboard
	target.Width, target.Height, target.DPI = width, height, dpi

	conn, err := (&net.Dialer{Timeout: 5 * time.Second}).DialContext(ctx, "tcp", s.cfg.Guacd)
	if err != nil {
		s.log.Error("guacd cannot be reached", "address", s.cfg.Guacd, "error", err.Error())
		return fail("gateway_failed", "The part of the server that speaks RDP and VNC is not running.", serverError)
	}
	defer conn.Close()
	defer context.AfterFunc(ctx, func() { conn.Close() })()
	conn.SetDeadline(time.Now().Add(gatewayConnectTimeout)) //nolint:errcheck
	reader, err := guac.Handshake(conn, target)
	if err != nil {
		var status *guac.StatusError
		if errors.As(err, &status) {
			return fail(named(status.Code, false), status.Message, status.Code)
		}
		s.log.Error("guacd handshake failed", "session_id", sess.ID, "error", err.Error())
		return fail("gateway_failed", "The connection could not be started.", serverError)
	}
	conn.SetDeadline(time.Time{}) //nolint:errcheck

	// From the computer to the browser, as it is. The session counts as connected at the
	// first "sync": that is the first finished picture. A refused sign-in arrives as an
	// error before it, although guacd said "ready".
	fromGuacd := make(chan tunnelEnd, 1)
	// A browser hangs up as soon as it is told of an error, often before guacd does. What the
	// computer reported is kept here, so that it is recorded and not "the person left".
	var reported atomic.Pointer[tunnelEnd]
	go func() {
		connected := false
		ending := func(status *guac.StatusError) tunnelEnd {
			end := tunnelEnd{"FAILED", "connection_failed", "gateway_failed"}
			if connected {
				end = tunnelEnd{"ENDED", "ended_by_host", ""}
			}
			if status != nil {
				end.detail = named(status.Code, connected)
			}
			return end
		}
		var status *guac.StatusError
		var batch strings.Builder
		over := false
		for {
			raw, parts, err := reader.Next()
			if err != nil {
				break
			}
			batch.Reset()
			for {
				switch parts[0] {
				case "error":
					status = guac.ErrorOf(parts)
					end := ending(status)
					reported.Store(&end)
				case "sync":
					if !connected {
						// A session that is over by now gets no picture: this tunnel stops.
						if err := s.tunnelConnected(ctx, sess.ID); err != nil {
							s.log.Warn("gateway session not marked connected", "session_id", sess.ID, "error", err.Error())
							over = true
							break
						}
						connected = true
					}
				}
				if over {
					break
				}
				batch.WriteString(raw)
				if !reader.Buffered() || batch.Len() > 64<<10 {
					break
				}
				if raw, parts, err = reader.Next(); err != nil {
					break
				}
			}
			if over || say(batch.String()) != nil || err != nil {
				break
			}
		}
		fromGuacd <- ending(status)
	}()

	// From the browser to the computer: only whole instructions, and only those its grant allows.
	fromBrowser := make(chan struct{})
	go func() {
		defer close(fromBrowser)
		var pass strings.Builder
		for {
			kind, data, err := ws.Read(ctx)
			if err != nil {
				return
			}
			if kind != websocket.MessageText {
				continue
			}
			pass.Reset()
			for instructions := guac.NewReader(bytes.NewReader(data), len(data)+1); ; {
				raw, parts, err := instructions.Next()
				if err != nil {
					break
				}
				switch {
				case parts[0] == "":
					// The tunnel's own messages stop here. A ping is answered so the browser
					// knows the connection is alive.
					if len(parts) == 3 && parts[1] == "ping" {
						say(raw) //nolint:errcheck
					}
				case guac.Allowed(parts[0], control, clipboard):
					pass.WriteString(raw)
				}
			}
			if pass.Len() > 0 {
				if _, err := conn.Write([]byte(pass.String())); err != nil {
					return
				}
			}
		}
	}()

	select {
	case end := <-fromGuacd:
		return end
	case <-fromBrowser:
		conn.Write([]byte(guac.Encode("disconnect"))) //nolint:errcheck
		if end := reported.Load(); end != nil {
			return *end
		}
	case <-ctx.Done():
	}
	// The browser left, or the session was ended from somewhere else (then this changes nothing).
	return tunnelEnd{"ENDED", "ended_by_controller", ""}
}

// tunnelConnected marks a gateway session CONNECTED: the remote screen is there.
func (s *Server) tunnelConnected(ctx context.Context, id uuid.UUID) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		sess, err := s.lockSession(ctx, tx, id)
		if err != nil {
			return err
		}
		if sess.State != "AUTHORIZED" {
			return fmt.Errorf("the session is %s", sess.State)
		}
		// While connected, the only deadline is the end of the grant.
		if err := s.move(ctx, tx, sess, "CONNECTED", change{deadline: sess.grantExpires, set: `connected_at=$8, host_connected=true, controller_connected=true`, args: []any{s.now()}}); err != nil {
			return err
		}
		return s.audit(ctx, tx, auditEntry{Event: "session.connected", Outcome: "success", DeviceID: &sess.DeviceID, DeviceName: sess.DeviceName,
			SessionID: &sess.ID, ActorID: &sess.UserID, ActorName: sess.UserName, Metadata: map[string]string{"route": "gateway"}})
	})
}

// finishTunnel records how a tunnel's session ended. A session that was already ended from
// somewhere else stays as it is.
func (s *Server) finishTunnel(sess *session, end tunnelEnd) {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	err := s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		current, err := s.lockSession(ctx, tx, sess.ID)
		if err != nil {
			return err
		}
		entry := auditEntry{ActorName: "server", Metadata: map[string]string{}}
		if end.reason == "ended_by_controller" {
			entry.ActorID, entry.ActorName = &sess.UserID, sess.UserName
		}
		if end.detail != "" {
			entry.Metadata["detail"] = end.detail
		}
		return s.finish(ctx, tx, out, current, end.to, end.reason, entry)
	})
	if err != nil {
		s.log.Error("gateway session not ended", "session_id", sess.ID, "error", err.Error())
	}
}

// endOrphanTunnels ends the gateway sessions that no tunnel carries and no browser can
// still open: what a server that stopped left behind. It runs once, before the server
// takes requests.
func (s *Server) endOrphanTunnels(ctx context.Context) error {
	return s.inTx(ctx, func(tx pgx.Tx, out *outbox) error {
		rows, err := tx.Query(ctx, `SELECT id FROM sessions s WHERE s.tenant_id=$1 AND s.active AND s.route='gateway' AND s.controller_device_id IS NULL
			ORDER BY id FOR UPDATE`, s.tenantID)
		if err != nil {
			return err
		}
		ids, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
		if err != nil {
			return err
		}
		for _, id := range ids {
			if s.tunnels.carrying(id) {
				continue
			}
			sess, err := s.lockSession(ctx, tx, id)
			if err != nil {
				return err
			}
			if err := s.finish(ctx, tx, out, sess, "FAILED", "server_restarted", auditEntry{ActorName: "server"}); err != nil {
				return err
			}
		}
		return nil
	})
}

// reachTCP opens a connection to each address in turn and closes it again. It gives the
// first address that answered.
func reachTCP(ctx context.Context, addrs []netip.Addr, port int) (netip.Addr, error) {
	var last error
	for _, addr := range addrs {
		conn, err := (&net.Dialer{Timeout: gatewayReachTimeout}).DialContext(ctx, "tcp", netip.AddrPortFrom(addr, uint16(port)).String())
		if err == nil {
			conn.Close()
			return addr, nil
		}
		last = err
	}
	return netip.Addr{}, last
}
