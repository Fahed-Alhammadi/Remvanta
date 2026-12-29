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
	"github.com/jackc/pgx/v5"
)

// Signaling: every enrolled app keeps one WebSocket open to /ws/v1. The server uses it to
// ask a host for approval, to hand out grants, to pass WebRTC setup messages between the
// two ends of a session, and to say when a session must stop.

const (
	signalMaxBytes  = 64 * 1024
	signalQueue     = 256 // more than heldMost, so that a device can be told all it missed
	signalWriteWait = 10 * time.Second
	signalPingEvery = 15 * time.Second
	// A device may send this many messages at once, refilled at signalRate a second. ICE
	// candidates arrive in bursts; anything far beyond that is a broken or hostile client.
	signalBurst = 200
	signalRate  = 50
	// A device signs in again every few minutes and is away for a moment then. What it must
	// not miss is held for it: this long, and no more than this.
	heldFor   = 30 * time.Second
	heldMost  = 128
	heldBytes = 256 * 1024
	// pageBack is how long a page has to go on with its session after its connection was closed because one
	// end goes away. On a slow way, and with a proxy that starts again, a page needs several seconds.
	pageBack = 10 * time.Second
)

// kept says which messages wait for a device that is away. Requests, grants and states do
// not: resync tells it what holds now. The rest would be lost for good.
func kept(typ string) bool {
	switch typ {
	case "rtc.hello", "rtc.offer", "rtc.answer", "rtc.ice", "tunnel.offer", "tunnel.answer", "session.ended", "session.revoked":
		return true
	}
	return false
}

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

// hub knows which devices are connected. A computer has one connection: a new one replaces the
// old one. A browser has one for each computer it controls, in a window of its own. It lives in
// memory, which is right for a server that is a single process.
type hub struct {
	mu    sync.Mutex
	conns map[place]*signalConn
	held  map[place][]queued // never an empty list
	// left holds the windows of each browser: zero while one is connected, else when it went
	// away. It counts until what was held for it is too old.
	left map[uuid.UUID]map[string]time.Time
	// closing holds the sessions of pages that may be closed, until the page goes on with them or its time is over.
	closing map[uuid.UUID]pageGone
}

// pageGone is a session whose page went away at a time of the server's clock.
type pageGone struct {
	browser deviceAuth
	at      time.Time
}

// place is one end of a connection. The window is the computer a browser controls in it, and
// empty for a computer and for a page from before 0.12.
type place struct {
	device uuid.UUID
	window string
}

type queued struct {
	raw  []byte
	keep bool
	at   time.Time
}

type signalConn struct {
	device deviceAuth
	window string
	host   string // the name the device used to reach this server; the relay is at the same name
	queue  chan queued
	cancel context.CancelFunc
	// The device was told what it missed. Until then, new messages wait behind the held ones,
	// and again once the connection is given up because its queue is full.
	caughtUp bool
	// The device was disconnected on purpose: nothing it did not get is kept.
	dropped bool
	// A message that could not be written. Only the writer touches it, until it is done.
	unsent *queued
}

func (c *signalConn) place() place { return place{c.device.ID, c.window} }

func newHub() *hub {
	return &hub{conns: map[place]*signalConn{}, held: map[place][]queued{}, left: map[uuid.UUID]map[string]time.Time{},
		closing: map[uuid.UUID]pageGone{}}
}

// maxWindows is how many computers one browser controls at once.
const maxWindows = 16

// room says whether a browser may open this window as well.
func (h *hub) room(at place) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.conns[at] != nil || len(h.left[at.device]) < maxWindows
}

func (h *hub) add(c *signalConn) {
	h.mu.Lock()
	at := c.place()
	old := h.conns[at]
	h.conns[at] = c
	if at.window != "" {
		if h.left[at.device] == nil {
			h.left[at.device] = map[string]time.Time{}
		}
		h.left[at.device][at.window] = time.Time{}
	}
	h.mu.Unlock()
	if old != nil {
		old.cancel()
	}
}

// gone notes that a window went away, or forgets it.
func (h *hub) gone(at place, forget bool) {
	windows := h.left[at.device]
	if _, known := windows[at.window]; !known {
		return
	}
	windows[at.window] = time.Now()
	if forget {
		delete(windows, at.window)
	}
	if len(windows) == 0 {
		delete(h.left, at.device)
	}
}

// remove takes a connection out once its writer has stopped. What it did not get to send
// goes to the device's newer connection or waits for the next one.
func (h *hub) remove(c *signalConn) {
	h.mu.Lock()
	defer h.mu.Unlock()
	at := c.place()
	if h.conns[at] == c {
		delete(h.conns, at)
		h.gone(at, c.dropped)
	}
	if c.dropped {
		return
	}
	var left []queued
	if c.unsent != nil && c.unsent.keep {
		left = append(left, *c.unsent)
	}
	for len(c.queue) > 0 {
		if m := <-c.queue; m.keep {
			left = append(left, m)
		}
	}
	now := h.conns[at]
	if now != nil && now.dropped {
		return
	}
	// It is older than what waits already.
	if now == nil || !now.caughtUp {
		h.hold(at, append(left, h.held[at]...))
		return
	}
	for _, m := range left {
		h.give(at, m)
	}
}

// catchUp sends a device what was held for it. It is called after resync, because a setup
// message means nothing to a device that does not have the grant yet.
func (h *hub) catchUp(c *signalConn) {
	h.mu.Lock()
	defer h.mu.Unlock()
	at := c.place()
	if h.conns[at] != c {
		return
	}
	c.caughtUp = true
	held := h.held[at]
	delete(h.held, at)
	for _, m := range held {
		if time.Since(m.at) < heldFor {
			h.give(at, m)
		}
	}
}

// tidy forgets messages that nobody came back for.
func (h *hub) tidy(now time.Time) {
	h.mu.Lock()
	defer h.mu.Unlock()
	for at, held := range h.held {
		if now.Sub(held[len(held)-1].at) >= heldFor {
			delete(h.held, at)
		}
	}
	for device, windows := range h.left {
		for window, since := range windows {
			if !since.IsZero() && now.Sub(since) >= heldFor {
				h.gone(place{device, window}, true)
			}
		}
	}
}

// current says whether this is still the device's connection. A page that is loaded again may have a new one already.
func (h *hub) current(c *signalConn) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.conns[c.place()] == c
}

// close notes that the page of these sessions may be closed.
func (h *hub) close(browser deviceAuth, at time.Time, sessions []uuid.UUID) {
	h.mu.Lock()
	defer h.mu.Unlock()
	for _, id := range sessions {
		h.closing[id] = pageGone{browser, at}
	}
}

// goesOn forgets that a session's page may be closed.
func (h *hub) goesOn(session uuid.UUID) {
	h.mu.Lock()
	defer h.mu.Unlock()
	delete(h.closing, session)
}

// isClosed says whether a session's page had its time to come back and did not.
func (h *hub) isClosed(session uuid.UUID, now time.Time) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	c, known := h.closing[session]
	return known && now.Sub(c.at) >= pageBack
}

// closed gives the sessions whose page did not come back, with the browser of each.
func (h *hub) closed(now time.Time) map[uuid.UUID]deviceAuth {
	h.mu.Lock()
	defer h.mu.Unlock()
	over := map[uuid.UUID]deviceAuth{}
	for id, c := range h.closing {
		if now.Sub(c.at) >= pageBack {
			over[id] = c.browser
		}
	}
	return over
}

func (h *hub) waiting(device uuid.UUID) int {
	h.mu.Lock()
	defer h.mu.Unlock()
	n := 0
	for at, held := range h.held {
		if at.device == device {
			n += len(held)
		}
	}
	return n
}

// any gives one of a device's connections.
func (h *hub) any(device uuid.UUID) *signalConn {
	if c := h.conns[place{device: device}]; c != nil {
		return c
	}
	for window := range h.left[device] {
		if c := h.conns[place{device, window}]; c != nil {
			return c
		}
	}
	return nil
}

func (h *hub) connected(device uuid.UUID) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	return h.any(device) != nil
}

// relayHost is the name this device reached the server by, in the window for this computer.
func (h *hub) relayHost(device, computer uuid.UUID) string {
	h.mu.Lock()
	defer h.mu.Unlock()
	c := h.conns[h.about(device, computer)]
	if c == nil {
		c = h.any(device)
	}
	if c == nil {
		return ""
	}
	return c.host
}

// about is where a device hears of a session with this computer: a browser in the window it
// has for it.
func (h *hub) about(device, computer uuid.UUID) place {
	at := place{device, computer.String()}
	if _, known := h.left[device][at.window]; known {
		return at
	}
	return place{device: device}
}

// send queues a message for a device. A device that is not connected gets it when it comes
// back soon, if it is one to keep, and misses it otherwise; a device too slow to keep up is
// disconnected, never waited for.
func (h *hub) send(at place, message []byte, keep bool) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.give(at, queued{message, keep, time.Now()})
}

// tell is send for a message about a session with this computer.
func (h *hub) tell(device, computer uuid.UUID, message []byte, keep bool) {
	h.mu.Lock()
	defer h.mu.Unlock()
	at, m := h.about(device, computer), queued{message, keep, time.Now()}
	h.give(at, m)
	// A page from before 0.12 has no window and may be the one with this session. Each page ignores what is not
	// about its own.
	if whole := (place{device: device}); at != whole && h.conns[whole] != nil {
		h.give(whole, m)
	}
}

// give is send for a caller that holds the lock.
func (h *hub) give(at place, m queued) {
	c := h.conns[at]
	if c != nil && c.dropped {
		return
	}
	if c != nil && (c.caughtUp || !m.keep) {
		select {
		case c.queue <- m:
			return
		default:
			c.caughtUp = false
			c.cancel()
		}
	}
	if m.keep {
		h.hold(at, append(h.held[at], m))
	}
}

// hold sets what waits for a device, oldest first, and drops the oldest beyond the limits.
// A message too large to wait at all is left out: real ones are a few KB.
func (h *hub) hold(at place, messages []queued) {
	held, size := make([]queued, 0, len(messages)), 0
	for _, m := range messages {
		if len(m.raw) <= heldBytes {
			held, size = append(held, m), size+len(m.raw)
		}
	}
	for len(held) > heldMost || size > heldBytes {
		size -= len(held[0].raw)
		held = held[1:]
	}
	if len(held) == 0 {
		delete(h.held, at)
		return
	}
	h.held[at] = held
}

// drop disconnects a device, for example when it is revoked. Nothing waits for it.
func (h *hub) drop(device uuid.UUID) {
	h.mu.Lock()
	places := []place{{device: device}}
	for window := range h.left[device] {
		places = append(places, place{device, window})
	}
	var ended []*signalConn
	for _, at := range places {
		delete(h.held, at)
		if c := h.conns[at]; c != nil {
			c.dropped = true
			ended = append(ended, c)
		} else {
			h.gone(at, true)
		}
	}
	h.mu.Unlock()
	for _, c := range ended {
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
	// A browser controls each computer in a window of its own, and names it here.
	window := ""
	if q.dev.Platform == "browser" {
		if computer, err := uuid.Parse(q.r.URL.Query().Get("window")); err == nil {
			window = computer.String()
		}
		if window != "" && !s.hub.room(place{q.dev.ID, window}) {
			return errConflict("TOO_MANY_WINDOWS", "This browser controls as many computers as it can.")
		}
	}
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
	conn := &signalConn{device: *q.dev, window: window, host: host, queue: make(chan queued, signalQueue), cancel: cancel}
	s.hub.add(conn)
	written := make(chan struct{})
	defer func() {
		cancel()
		<-written
		s.hub.remove(conn)
	}()

	// Writer: the only goroutine that writes to the socket.
	go func() {
		defer close(written)
		defer cancel()
		ping := time.NewTicker(signalPingEvery)
		defer ping.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case message := <-conn.queue:
				wctx, done := context.WithTimeout(ctx, signalWriteWait)
				err := ws.Write(wctx, websocket.MessageText, message.raw)
				done()
				if err != nil {
					conn.unsent = &message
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

	s.hub.send(conn.place(), s.envelope("hello", uuid.Nil, 0, map[string]any{
		"device_id": conn.device.ID, "lease_seconds": int(leaseDuration.Seconds()), "lease_renew_seconds": int(leaseRenewEvery.Seconds()),
		"max_message_bytes": signalMaxBytes}), false)
	if err := s.resync(ctx, conn.device.ID, window); err != nil {
		s.log.Error("signaling resync failed", "device_id", conn.device.ID, "error", err.Error())
	}

	s.hub.catchUp(conn)

	tokens, last := float64(signalBurst), time.Now()
	for {
		kind, data, err := ws.Read(ctx)
		if err != nil {
			status := websocket.StatusNormalClosure
			if errors.Is(err, context.Canceled) {
				status = websocket.StatusPolicyViolation
			}
			if window != "" && websocket.CloseStatus(err) == websocket.StatusGoingAway {
				s.pageClosed(context.WithoutCancel(ctx), conn)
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

// pageClosed notes which sessions a browser had in a window whose connection was closed because one end goes away. A
// page that is closed says so itself, but a browser does not always send that; what it says for the page does come. A
// proxy that reads its configuration again says the same to both ends, so this is only a hint: endClosed ends a session
// when its page does not go on with it in time. What the page asks for later, loaded again, is not touched.
func (s *Server) pageClosed(ctx context.Context, conn *signalConn) {
	if !s.hub.current(conn) {
		return
	}
	rows, err := s.db.Query(ctx, `SELECT id FROM sessions WHERE tenant_id=$1 AND active AND controller_device_id=$2 AND host_device_id=$3`,
		s.tenantID, conn.device.ID, conn.window)
	if err != nil {
		s.log.Error("a closed page was not looked after", "error", err.Error())
		return
	}
	ids, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
	if err != nil {
		s.log.Error("a closed page was not looked after", "error", err.Error())
		return
	}
	s.hub.close(conn.device, s.now(), ids)
}

// endClosed ends the sessions whose page did not come back. The word it gives is that of an interruption: if the page is
// there after all, it connects again by itself where nobody has to be asked.
func (s *Server) endClosed(ctx context.Context) {
	now := s.now()
	for id, browser := range s.hub.closed(now) {
		// A page that comes back in this moment is first or too late: both hold the session's row.
		still := func() bool { return s.hub.isClosed(id, now) }
		if err := s.endIf(ctx, browser, id, "connection_lost", still); err != nil {
			s.log.Error("the session of a closed page was not ended", "session_id", id, "error", err.Error())
		}
		// Not tried again: without its page the lease ends it soon. A page that came back and went away once more has its time.
		if still() {
			s.hub.goesOn(id)
		}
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
		s.hub.send(conn.place(), out, false)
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
	case "rtc.hello", "rtc.offer", "rtc.answer", "rtc.ice", "tunnel.offer", "tunnel.answer":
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
			(p.State == "connected" && p.Route != "direct" && p.Route != "relay" && p.Route != "server") {
			err = errInvalid("state must be connected (with route direct, relay or server) or reconnecting.", nil)
			break
		}
		err = s.reportTransport(ctx, conn.device, id, p.State, p.Route)
	case "session.activity":
		var p struct {
			Kind  string `json:"kind"`
			Bytes int64  `json:"bytes"`
			Files *int64 `json:"files"`
		}
		if json.Unmarshal(in.Payload, &p) != nil || p.Bytes < 0 || (p.Files != nil && *p.Files < 1) {
			err = errInvalid("An activity needs a kind and a size, and files is a number from 1.", nil)
			break
		}
		err = s.reportActivity(ctx, conn.device, id, p.Kind, p.Bytes, p.Files)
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

// grantedSession reads a session for one of its ends, which may only use it while it has a grant.
func (s *Server) grantedSession(ctx context.Context, device, id uuid.UUID) (*session, error) {
	sess, err := scanSession(s.db.QueryRow(ctx, `SELECT `+sessionColumns+sessionFrom+`WHERE s.id=$1 AND s.tenant_id=$2`, id, s.tenantID))
	if err != nil && !isNoRows(err) {
		return nil, err
	}
	if err != nil || sess.roleOf(device) == "" {
		return nil, errNotYourSession
	}
	if !granted(sess.State) {
		return nil, errConflict("INVALID_STATE", "This session is not authorized.")
	}
	return sess, nil
}

// refreshRelay gives an endpoint new relay credentials before the old ones run out.
func (s *Server) refreshRelay(ctx context.Context, device deviceAuth, id uuid.UUID) error {
	sess, err := s.grantedSession(ctx, device.ID, id)
	if err != nil {
		return err
	}
	s.hub.tell(device.ID, sess.DeviceID, s.envelope("relay.credentials", sess.ID, sess.version, map[string]any{"ice_servers": s.iceServers(sess, device.ID)}), false)
	return nil
}

// signalingRoute is the plain HTTP handler for /ws/v1: a device token, then the upgrade.
func (s *Server) signalingRoute() http.Handler { return s.wrap(deviceToken, nil, s.signaling) }
