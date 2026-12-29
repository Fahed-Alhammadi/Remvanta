package api

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"maps"
	"net"
	"net/http"
	"slices"
	"strconv"
	"sync"
	"sync/atomic"
	"time"

	"github.com/coder/websocket"
	"github.com/google/uuid"
)

// The tunnel: a second way for a session, for when the two ends cannot reach each other. Each
// opens a WebSocket to /ws/v1/tunnel and the server passes binary messages from one to the
// other. They are sealed from end to end: the server never opens them and logs nothing of them.

const (
	// A frame has at most 32 KB of content.
	tunnelMaxBytes = 40 * 1024
	// An end that cannot take one message in this time, or answers no ping, is cut.
	tunnelStall = 10 * time.Second
	// How long an end has to say goodbye once it is cut. Nothing is passed on in that time.
	tunnelCloseWait = time.Second
)

// What the ends are told when the server closes a tunnel. The contract says what each means.
const (
	closeBeginAgain   websocket.StatusCode = 4001
	closeSessionEnded websocket.StatusCode = 4002
)

// tunnels knows the open tunnel of each session. Like the hub it lives in memory.
type tunnels struct {
	mu   sync.Mutex
	open map[uuid.UUID]*tunnelPair
}

// tunnelPair is one tunnel, with one end or both. When one end goes the other is cut too: every
// tunnel has keys of its own, so the two can only begin again together.
type tunnelPair struct {
	n    uint32
	ends map[string]*tunnelEnd // by role
}

func (p *tunnelPair) cut(code websocket.StatusCode, reason string) {
	for _, e := range p.ends {
		e.cut(code, reason)
	}
}

type tunnelEnd struct {
	ws   *websocket.Conn
	conn net.Conn // what ws runs on
	role string
	n    uint32
	pair *tunnelPair // nil when the end was refused
	// paired is closed once peer is set.
	paired chan struct{}
	peer   *tunnelEnd
	// gone is closed when the end is cut, and closed once its connection is closed.
	once         sync.Once
	gone, closed chan struct{}
	// Since when the server waits for a message from this end, in Unix nanoseconds. Zero while it
	// passes one on.
	waiting atomic.Int64
	// When the last message or ping went to this end, in Unix nanoseconds. Zero while a message is
	// being written.
	sent atomic.Int64
}

func newTunnelEnd(ws *websocket.Conn, conn net.Conn, role string, n uint32) *tunnelEnd {
	e := &tunnelEnd{ws: ws, conn: conn, role: role, n: n, paired: make(chan struct{}), gone: make(chan struct{}), closed: make(chan struct{})}
	e.sent.Store(time.Now().UnixNano())
	return e
}

// cut closes an end's connection and does not wait for it. The first reason counts.
func (e *tunnelEnd) cut(code websocket.StatusCode, reason string) {
	e.once.Do(func() {
		close(e.gone)
		go func() {
			defer close(e.closed)
			// Close waits for the other side's goodbye, much longer than an ended session may last.
			force := time.AfterFunc(tunnelCloseWait, func() { e.conn.Close() }) //nolint:errcheck
			defer force.Stop()
			e.ws.Close(code, reason) //nolint:errcheck
		}()
	})
}

// join adds an end to its session's tunnel. The ends of an older tunnel are cut, and so is this
// one if it is the older. The same device again means that its last connection is lost, and what
// was in it with it: that tunnel is over as well.
func (t *tunnels) join(session uuid.UUID, e *tunnelEnd) {
	t.mu.Lock()
	defer t.mu.Unlock()
	pair := t.open[session]
	if pair != nil && e.n < pair.n {
		e.cut(closeBeginAgain, "there is a newer tunnel")
		return
	}
	if pair != nil && (e.n > pair.n || pair.ends[e.role] != nil) {
		pair.cut(closeBeginAgain, "there is a newer tunnel")
		pair = nil
	}
	if pair == nil {
		pair = &tunnelPair{n: e.n, ends: map[string]*tunnelEnd{}}
		t.open[session] = pair
	}
	for _, other := range pair.ends {
		e.peer, other.peer = other, e
		close(e.paired)
		close(other.paired)
	}
	e.pair, pair.ends[e.role] = pair, e
}

// leave takes an end out, and the other end with it.
func (t *tunnels) leave(session uuid.UUID, e *tunnelEnd) {
	t.mu.Lock()
	defer t.mu.Unlock()
	e.cut(closeBeginAgain, "the connection is lost")
	if e.pair == nil {
		return
	}
	e.pair.cut(closeBeginAgain, "the other end is gone")
	if t.open[session] == e.pair {
		delete(t.open, session)
	}
}

// sessions gives the sessions that have a tunnel.
func (t *tunnels) sessions() []uuid.UUID {
	t.mu.Lock()
	defer t.mu.Unlock()
	return slices.Collect(maps.Keys(t.open))
}

// end cuts the tunnel of a session that has ended.
func (t *tunnels) end(session uuid.UUID) {
	t.mu.Lock()
	defer t.mu.Unlock()
	if pair := t.open[session]; pair != nil {
		pair.cut(closeSessionEnded, "the session has ended")
		delete(t.open, session)
	}
}

// pass gives the other end what this one sends, until one of them is gone. There is no queue:
// the next message is read when the last one was taken, so a slow reader slows the sender.
func (e *tunnelEnd) pass(ctx context.Context) {
	data := bytes.NewBuffer(make([]byte, 0, tunnelMaxBytes+bytes.MinRead))
	for {
		e.waiting.Store(time.Now().UnixNano())
		kind, message, err := e.ws.Reader(ctx)
		if err == nil {
			data.Reset()
			_, err = data.ReadFrom(message)
		}
		e.waiting.Store(0)
		if err != nil {
			return // a message that is too large was answered already
		}
		if kind != websocket.MessageBinary {
			e.cut(websocket.StatusPolicyViolation, "only binary messages")
			return
		}
		select {
		case <-e.gone:
			return
		case <-e.paired:
		}
		select {
		case <-e.gone:
			return
		default:
		}
		if err := e.peer.send(ctx, data.Bytes()); err != nil {
			return
		}
	}
}

// send writes a message to this end. One that cannot take it in time loses its connection.
func (e *tunnelEnd) send(ctx context.Context, data []byte) error {
	e.sent.Store(0)
	defer func() { e.sent.Store(time.Now().UnixNano()) }()
	ctx, done := context.WithTimeout(ctx, tunnelStall)
	defer done()
	return e.ws.Write(ctx, websocket.MessageBinary, data)
}

// silent says that the server has heard nothing from this end for that long although it listened.
func (e *tunnelEnd) silent(long time.Duration) bool {
	since := e.waiting.Load()
	return since != 0 && time.Since(time.Unix(0, since)) >= long
}

// keepAlive sends a ping when nothing else went to this end for a while, so that proxies keep the
// connection, and cuts an end that is gone without a word.
//
// Not sooner: the library cuts a connection that does not take a ping in 5 seconds, and an end that
// is slow to take messages has longer than that. A missing answer alone does not tell either. It is
// only read in turn with the messages, and those wait while the other end is slow or not there.
func (e *tunnelEnd) keepAlive(every, stall time.Duration) {
	next := time.NewTimer(every)
	defer next.Stop()
	for {
		select {
		case <-e.gone:
			return
		case <-next.C:
		}
		last := e.sent.Load()
		if last == 0 {
			next.Reset(every)
			continue
		}
		if rest := every - time.Since(time.Unix(0, last)); rest > 0 {
			next.Reset(rest)
			continue
		}
		e.sent.CompareAndSwap(last, time.Now().UnixNano())
		ctx, done := context.WithTimeout(context.Background(), stall)
		err := e.ws.Ping(ctx)
		done()
		if err != nil && (!errors.Is(err, context.DeadlineExceeded) || e.silent(stall)) {
			e.cut(closeBeginAgain, "no answer") // the ping could not be written, or nothing comes back
			return
		}
		next.Reset(0) // the loop works out when the next one is due
	}
}

// hijacked keeps the connection under a WebSocket. The library has no way to close one at once
// while it is saying goodbye.
type hijacked struct {
	http.ResponseWriter
	conn net.Conn
}

func (h *hijacked) Hijack() (net.Conn, *bufio.ReadWriter, error) {
	conn, rw, err := http.NewResponseController(h.ResponseWriter).Hijack()
	h.conn = conn
	return conn, rw, err
}

func acceptTunnel(w http.ResponseWriter, r *http.Request, options *websocket.AcceptOptions) (*websocket.Conn, net.Conn, error) {
	h := &hijacked{ResponseWriter: w}
	ws, err := websocket.Accept(h, r, options)
	if err != nil {
		return nil, nil, err
	}
	ws.SetReadLimit(tunnelMaxBytes)
	return ws, h.conn, nil
}

// tunnel upgrades the request of one end of a granted session and passes its messages on.
func (s *Server) tunnel(q *request) error {
	query := q.r.URL.Query()
	id, err := uuid.Parse(query.Get("session"))
	if err != nil {
		return errNotYourSession
	}
	n, err := strconv.ParseUint(query.Get("n"), 10, 32)
	if err != nil || n == 0 {
		return errField("n", "Must be the number of the tunnel, from 1.")
	}
	sess, err := s.grantedSession(q.ctx(), q.dev.ID, id)
	if err != nil {
		return err
	}
	ws, conn, err := acceptTunnel(q.w, q.r, s.socketOptions(tunnelProtocol))
	if err != nil {
		return nil // Accept has already answered
	}
	ctx := context.WithoutCancel(q.ctx())
	e := newTunnelEnd(ws, conn, sess.roleOf(q.dev.ID), uint32(n))
	s.tunnels.join(id, e)
	defer func() {
		s.tunnels.leave(id, e)
		<-e.closed
	}()
	// The session can have ended after the first look and before join. From join on its end cuts
	// this connection.
	if _, err := s.grantedSession(ctx, q.dev.ID, id); err != nil {
		var ended *apiError
		if errors.As(err, &ended) {
			e.cut(closeSessionEnded, "the session has ended")
		} else {
			s.log.Error("tunnel failed", "session_id", id, "error", err.Error())
		}
		return nil
	}
	go e.keepAlive(signalPingEvery, tunnelStall)
	e.pass(ctx)
	return nil
}

// tunnelRoute is the plain HTTP handler for /ws/v1/tunnel: a device token, then the upgrade.
func (s *Server) tunnelRoute() http.Handler { return s.wrap(deviceToken, nil, s.tunnel) }
