package api

import (
	"context"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"net/url"
	"sync"
	"time"

	"github.com/coder/websocket"
	"github.com/google/uuid"
)

// Signaling: every enrolled app keeps one WebSocket open to /ws/v1. The server uses it to
// ask a host for approval, to hand out grants, to pass WebRTC setup messages between the
// two ends of a session, and to say when a session must stop.

const (
	signalMaxBytes  = 64 * 1024
	signalQueue     = 64
	signalWriteWait = 10 * time.Second
	signalPingEvery = 15 * time.Second
	// A device may send this many messages at once, refilled at signalRate a second. ICE
	// candidates arrive in bursts; anything far beyond that is a broken or hostile client.
	signalBurst = 200
	signalRate  = 50
)

// envelope is the outside of every signaling message.
type envelope struct {
	V            int             `json:"v"`
	Type         string          `json:"type"`
	SessionID    *uuid.UUID      `json:"session_id,omitempty"`
	EventVersion int64           `json:"event_version,omitempty"`
	MessageID    uuid.UUID       `json:"message_id"`
	SentAt       string          `json:"sent_at,omitempty"`
	InReplyTo    *uuid.UUID      `json:"in_reply_to,omitempty"`
	Payload      json.RawMessage `json:"payload"`
}

func (s *Server) envelope(typ string, sessionID uuid.UUID, version int64, payload any) []byte {
	raw, err := json.Marshal(payload)
	if err != nil {
		raw = []byte("{}")
	}
	e := envelope{V: 1, Type: typ, EventVersion: version, MessageID: uuid.Must(uuid.NewV7()),
		SentAt: s.now().UTC().Format(time.RFC3339), Payload: raw}
	if sessionID != uuid.Nil {
		e.SessionID = &sessionID
	}
	out, _ := json.Marshal(e)
	return out
}

// ---------------------------------------------------------------- the hub

// hub knows which devices are connected. One connection per device: a new one replaces the
// old one. It lives in memory, which is right for a server that is a single process.
type hub struct {
	mu    sync.Mutex
	conns map[uuid.UUID]*signalConn
}

type signalConn struct {
	device deviceAuth
	host   string // the name the device used to reach this server; the relay is at the same name
	queue  chan []byte
	cancel context.CancelFunc
}

func newHub() *hub { return &hub{conns: map[uuid.UUID]*signalConn{}} }

func (h *hub) add(c *signalConn) {
	h.mu.Lock()
	old := h.conns[c.device.ID]
	h.conns[c.device.ID] = c
	h.mu.Unlock()
	if old != nil {
		old.cancel()
	}
}

func (h *hub) remove(c *signalConn) {
	h.mu.Lock()
	if h.conns[c.device.ID] == c {
		delete(h.conns, c.device.ID)
	}
	h.mu.Unlock()
}

func (h *hub) connected(device uuid.UUID) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.conns[device] != nil
}

func (h *hub) relayHost(device uuid.UUID) string {
	h.mu.Lock()
	defer h.mu.Unlock()
	if c := h.conns[device]; c != nil {
		return c.host
	}
	return ""
}

// send queues a message for a device. A device that is not connected misses it and catches
// up when it reconnects; a device too slow to keep up is disconnected, never waited for.
func (h *hub) send(device uuid.UUID, message []byte) {
	h.mu.Lock()
	c := h.conns[device]
	h.mu.Unlock()
	if c == nil {
		return
	}
	select {
	case c.queue <- message:
	default:
		c.cancel()
	}
}

// drop disconnects a device, for example when it is revoked.
func (h *hub) drop(device uuid.UUID) {
	h.mu.Lock()
	c := h.conns[device]
	h.mu.Unlock()
	if c != nil {
		c.cancel()
	}
}

// ---------------------------------------------------------------- the connection

// socketOptions is how a WebSocket is accepted. Apps send no Origin header. A browser page
// does, and it must be this server's own: the address the request came to or, behind a
// reverse proxy that puts its own name there, the public address the server was told.
func (s *Server) socketOptions(protocol string) *websocket.AcceptOptions {
	options := &websocket.AcceptOptions{Subprotocols: []string{protocol}}
	if u, err := url.Parse(s.cfg.PublicURL); err == nil && u.Host != "" {
		// A browser leaves the port out of Origin when it is the usual one for the scheme.
		host := u.Host
		if (u.Scheme == "https" && u.Port() == "443") || (u.Scheme == "http" && u.Port() == "80") {
			host = u.Hostname()
		}
		options.OriginPatterns = []string{host}
	}
	return options
}

// signaling upgrades an authenticated device's request to a WebSocket and serves it.
func (s *Server) signaling(q *request) error {
	ws, err := websocket.Accept(q.w, q.r, s.socketOptions(signalProtocol))
	if err != nil {
		return nil // Accept has already answered
	}
	ws.SetReadLimit(signalMaxBytes)
	ctx, cancel := context.WithCancel(context.WithoutCancel(q.ctx()))
	defer cancel()

	// The relay's name for this device: the one set in Settings, else the address people
	// use (behind a proxy the Host header may be the proxy's own), else the one it came to.
	host := s.set().Relay.Host
	if u, err := url.Parse(s.cfg.PublicURL); host == "" && err == nil {
		host = u.Hostname()
	}
	if host == "" {
		if h, _, err := net.SplitHostPort(q.r.Host); err == nil {
			host = h
		} else {
			host = q.r.Host
		}
	}
	conn := &signalConn{device: *q.dev, host: host, queue: make(chan []byte, signalQueue), cancel: cancel}
	s.hub.add(conn)
	defer s.hub.remove(conn)

	// Writer: the only goroutine that writes to the socket.
	go func() {
		defer cancel()
		ping := time.NewTicker(signalPingEvery)
		defer ping.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case message := <-conn.queue:
				wctx, done := context.WithTimeout(ctx, signalWriteWait)
				err := ws.Write(wctx, websocket.MessageText, message)
				done()
				if err != nil {
					return
				}
			case <-ping.C:
				pctx, done := context.WithTimeout(ctx, signalWriteWait)
				err := ws.Ping(pctx)
				done()
				if err != nil {
					return
				}
			}
		}
	}()

	s.hub.send(conn.device.ID, s.envelope("hello", uuid.Nil, 0, map[string]any{
		"device_id": conn.device.ID, "lease_seconds": int(leaseDuration.Seconds()), "lease_renew_seconds": int(leaseRenewEvery.Seconds()),
		"max_message_bytes": signalMaxBytes}))
	if err := s.resync(ctx, conn.device.ID); err != nil {
		s.log.Error("signaling resync failed", "device_id", conn.device.ID, "error", err.Error())
	}

	tokens, last := float64(signalBurst), time.Now()
	for {
		kind, data, err := ws.Read(ctx)
		if err != nil {
			status := websocket.StatusNormalClosure
			if errors.Is(err, context.Canceled) {
				status = websocket.StatusPolicyViolation
			}
			ws.Close(status, "") //nolint:errcheck
			return nil
		}
		now := time.Now()
		tokens = min(signalBurst, tokens+now.Sub(last).Seconds()*signalRate)
		last = now
		if tokens < 1 || kind != websocket.MessageText {
			ws.Close(websocket.StatusPolicyViolation, "too many messages") //nolint:errcheck
			return nil
		}
		tokens--
		s.handleSignal(ctx, conn, data)
	}
}

// handleSignal acts on one message from a device and answers with an error message if it
// cannot. Message content is never logged: it holds network addresses and session setup.
func (s *Server) handleSignal(ctx context.Context, conn *signalConn, data []byte) {
	var in envelope
	fail := func(err error) {
		var ae *apiError
		if !errors.As(err, &ae) {
			s.log.Error("signaling message failed", "device_id", conn.device.ID, "type", in.Type, "error", err.Error())
			ae = &apiError{Code: "INTERNAL", Message: "Something went wrong."}
		}
		raw, _ := json.Marshal(map[string]any{"code": ae.Code, "message": ae.Message})
		e := envelope{V: 1, Type: "error", SessionID: in.SessionID, MessageID: uuid.Must(uuid.NewV7()),
			SentAt: s.now().UTC().Format(time.RFC3339), Payload: raw}
		if in.MessageID != uuid.Nil {
			e.InReplyTo = &in.MessageID
		}
		out, _ := json.Marshal(e)
		s.hub.send(conn.device.ID, out)
	}
	if err := json.Unmarshal(data, &in); err != nil || in.V != 1 || in.Type == "" {
		fail(errInvalid("Not a version 1 message.", nil))
		return
	}
	if in.SessionID == nil {
		fail(errInvalid("This message needs a session_id.", nil))
		return
	}
	id := *in.SessionID
	object := len(in.Payload) > 0 && in.Payload[0] == '{'

	var err error
	switch in.Type {
	case "session.decision":
		var p struct {
			Approve      *bool    `json:"approve"`
			Capabilities []string `json:"capabilities"`
		}
		if json.Unmarshal(in.Payload, &p) != nil || p.Approve == nil {
			err = errInvalid("A decision needs approve: true or false.", nil)
			break
		}
		err = s.decide(ctx, conn.device, id, *p.Approve, p.Capabilities)
	case "rtc.hello", "rtc.offer", "rtc.answer", "rtc.ice":
		if !object {
			err = errInvalid("The payload must be an object.", nil)
			break
		}
		err = s.relay(ctx, conn.device, id, in.Type, in.Payload)
	case "rtc.state":
		var p struct {
			State string `json:"state"`
			Route string `json:"route"`
		}
		if json.Unmarshal(in.Payload, &p) != nil || (p.State != "connected" && p.State != "reconnecting") ||
			(p.State == "connected" && p.Route != "direct" && p.Route != "relay") {
			err = errInvalid("state must be connected (with route direct or relay) or reconnecting.", nil)
			break
		}
		err = s.reportTransport(ctx, conn.device, id, p.State, p.Route)
	case "session.activity":
		var p struct {
			Kind  string `json:"kind"`
			Bytes int64  `json:"bytes"`
		}
		if json.Unmarshal(in.Payload, &p) != nil || p.Bytes < 0 {
			err = errInvalid("An activity needs a kind and a size.", nil)
			break
		}
		err = s.reportActivity(ctx, conn.device, id, p.Kind, p.Bytes)
	case "lease.renew":
		err = s.renewLease(ctx, conn.device, id)
	case "relay.refresh":
		err = s.refreshRelay(ctx, conn.device, id)
	case "session.end":
		err = s.endByEndpoint(ctx, conn.device, id, endDetail(in.Payload))
	default:
		err = errInvalid("Unknown message type.", nil)
	}
	if err != nil {
		fail(err)
	}
}

// refreshRelay gives an endpoint new relay credentials before the old ones run out.
func (s *Server) refreshRelay(ctx context.Context, device deviceAuth, id uuid.UUID) error {
	sess, err := scanSession(s.db.QueryRow(ctx, `SELECT `+sessionColumns+sessionFrom+`WHERE s.id=$1 AND s.tenant_id=$2`, id, s.tenantID))
	if err != nil && !isNoRows(err) {
		return err
	}
	if err != nil || sess.roleOf(device.ID) == "" {
		return errNotYourSession
	}
	if !granted(sess.State) {
		return errConflict("INVALID_STATE", "This session has ended.")
	}
	s.hub.send(device.ID, s.envelope("relay.credentials", sess.ID, sess.version, map[string]any{"ice_servers": s.iceServers(sess.ID, device.ID)}))
	return nil
}

// signalingRoute is the plain HTTP handler for /ws/v1: a device token, then the upgrade.
func (s *Server) signalingRoute() http.Handler { return s.wrap(deviceToken, nil, s.signaling) }
