package api

import (
	"bytes"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/coder/websocket"
	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
)

// patience is how long a test waits for something that should come at once. CI machines are slow.
const patience = 20 * time.Second

// dialTunnel opens the tunnel of a session as this endpoint.
func (w *world) dialTunnel(e *endpoint, query string, client *http.Client) (*websocket.Conn, *http.Response, error) {
	ctx, cancel := context.WithTimeout(context.Background(), patience)
	defer cancel()
	options := &websocket.DialOptions{HTTPClient: client, Subprotocols: []string{"remvanta.tunnel.v1"}, HTTPHeader: http.Header{"Authorization": {"Bearer " + e.token}}}
	if e.browser {
		options.Subprotocols = append(options.Subprotocols, "bearer."+e.token)
		options.HTTPHeader = http.Header{"Origin": {w.srv.URL}}
	}
	ws, res, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(w.srv.URL, "http")+"/ws/v1/tunnel?"+query, options)
	if err == nil {
		ws.SetReadLimit(-1)
		w.hn.t.Cleanup(func() { ws.CloseNow() }) //nolint:errcheck
	}
	return ws, res, err
}

func (w *world) openTunnel(e *endpoint, session string, n int) *websocket.Conn {
	w.hn.t.Helper()
	ws, _, err := w.dialTunnel(e, fmt.Sprintf("session=%s&n=%d", session, n), nil)
	if err != nil {
		w.hn.t.Fatalf("tunnel: %v", err)
	}
	if ws.Subprotocol() != "remvanta.tunnel.v1" {
		w.hn.t.Fatalf("the server chose the subprotocol %q", ws.Subprotocol())
	}
	return ws
}

// refusedTunnel expects an answer that is no tunnel and gives its body without the request's own id.
func (w *world) refusedTunnel(e *endpoint, query string, status int) string {
	w.hn.t.Helper()
	_, res, err := w.dialTunnel(e, query, nil)
	if err == nil || res == nil || res.StatusCode != status {
		w.hn.t.Fatalf("tunnel with %s: %v %v, want %d", query, res, err, status)
	}
	raw, _ := io.ReadAll(res.Body)
	var body struct{ Error map[string]any }
	var whole any
	if err := json.Unmarshal(raw, &whole); err != nil {
		w.hn.t.Fatalf("tunnel with %s was answered with %s", query, raw)
	}
	if err := contract.Components.Schemas["Error"].Value.VisitJSON(whole); err != nil {
		w.hn.t.Fatalf("tunnel with %s: the answer does not match the contract: %v", query, err)
	}
	if json.Unmarshal(raw, &body) != nil || body.Error["code"] == nil {
		w.hn.t.Fatalf("tunnel with %s was answered with %s", query, raw)
	}
	delete(body.Error, "request_id")
	return fmt.Sprint(body.Error)
}

func sendTunnel(t *testing.T, ws *websocket.Conn, data []byte) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), patience)
	defer cancel()
	if err := ws.Write(ctx, websocket.MessageBinary, data); err != nil {
		t.Fatalf("tunnel: write: %v", err)
	}
}

func expectTunnel(t *testing.T, ws *websocket.Conn, want []byte) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), patience)
	defer cancel()
	kind, data, err := ws.Read(ctx)
	if err != nil || kind != websocket.MessageBinary || !bytes.Equal(data, want) {
		t.Fatalf("tunnel: got %v, %d bytes, %v; want %d bytes", kind, len(data), err, len(want))
	}
}

// passes checks that the two ends reach each other.
func passes(t *testing.T, a, b *websocket.Conn) {
	t.Helper()
	sendTunnel(t, a, []byte("one way"))
	expectTunnel(t, b, []byte("one way"))
	sendTunnel(t, b, []byte("and back"))
	expectTunnel(t, a, []byte("and back"))
}

// closedWith waits for the server to close a connection. Nothing may arrive on it before that.
func closedWith(t *testing.T, ws *websocket.Conn, code websocket.StatusCode) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), patience)
	defer cancel()
	_, data, err := ws.Read(ctx)
	if got := websocket.CloseStatus(err); err == nil || got != code {
		t.Fatalf("tunnel: closed with %d (%v, %d bytes), want %d", got, err, len(data), code)
	}
}

func TestATunnelPassesMessagesInOrder(t *testing.T) {
	w := newBrowserWorld(t, "0.3.0")
	id := w.owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view"}}, 201).body["id"].(string)
	w.host.expect("session.requested")
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
	w.host.expect("session.authorized")
	host, page := w.openTunnel(w.host, id, 1), w.openTunnel(w.browser, id, 1)

	const count = 1000
	message := func(from byte, i int) []byte {
		data := bytes.Repeat([]byte{from}, 5+(i*41)%4000)
		binary.BigEndian.PutUint32(data[1:], uint32(i))
		return data
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Minute)
	defer cancel()
	var all sync.WaitGroup
	for _, way := range []struct {
		name     byte
		from, to *websocket.Conn
	}{{'h', host, page}, {'p', page, host}} {
		all.Go(func() {
			for i := range count {
				if err := way.from.Write(ctx, websocket.MessageBinary, message(way.name, i)); err != nil {
					t.Errorf("%c: write %d: %v", way.name, i, err)
					return
				}
			}
		})
		all.Go(func() {
			for i := range count {
				kind, data, err := way.to.Read(ctx)
				if err != nil || kind != websocket.MessageBinary || !bytes.Equal(data, message(way.name, i)) {
					t.Errorf("%c: message %d arrived as %v, %d bytes, %v", way.name, i, kind, len(data), err)
					return
				}
			}
		})
	}
	all.Wait()
}

// The end that comes first waits, and what it said meanwhile is not lost.
func TestATunnelWaitsForTheOtherEnd(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	host := w.openTunnel(w.host, id, 1)
	sendTunnel(t, host, []byte("first"))
	sendTunnel(t, host, []byte("second"))
	ctrl := w.openTunnel(w.ctrl, id, 1)
	expectTunnel(t, ctrl, []byte("first"))
	expectTunnel(t, ctrl, []byte("second"))
	passes(t, ctrl, host)
}

func TestWhoMayOpenATunnel(t *testing.T) {
	w := newWorld(t)
	id := w.request("view")
	of := func(session string) string { return "session=" + session + "&n=1" }

	// Asked for, but not granted yet.
	for _, e := range []*endpoint{w.host, w.ctrl} {
		if got := w.refusedTunnel(e, of(id), 409); !strings.Contains(got, "INVALID_STATE") {
			t.Fatalf("got %s", got)
		}
	}
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
	w.host.expect("session.authorized")
	w.ctrl.expect("session.authorized")

	// Not yours and not there are the same answer.
	stranger := w.hn.connect(w.srv, w.hn.enroll(w.owner, w.group))
	notYours := w.refusedTunnel(stranger, of(id), 404)
	for _, session := range []string{uuid.NewString(), "nonsense", ""} {
		if got := w.refusedTunnel(stranger, of(session), 404); got != notYours {
			t.Fatalf("%q was answered with %s, not %s", session, got, notYours)
		}
	}
	for _, n := range []string{"", "0", "-1", "x", "4294967296"} {
		w.refusedTunnel(w.host, "session="+id+"&n="+n, 400)
	}
	w.refusedTunnel(&endpoint{token: "nope"}, of(id), 401)

	// A web page on another site cannot open it, even with a token.
	_, res, err := websocket.Dial(context.Background(), "ws"+strings.TrimPrefix(w.srv.URL, "http")+"/ws/v1/tunnel?"+of(id),
		&websocket.DialOptions{Subprotocols: []string{"remvanta.tunnel.v1", "bearer." + w.ctrl.token}, HTTPHeader: http.Header{"Origin": {"https://evil.example"}}})
	if err == nil || res == nil || res.StatusCode != 403 {
		t.Fatalf("a cross-site page opened a tunnel: %v %v", res, err)
	}

	// The strangers changed nothing for the two ends.
	passes(t, w.openTunnel(w.host, id, 1), w.openTunnel(w.ctrl, id, 1))

	w.ctrl.send("session.end", id, map[string]any{})
	w.ended(id, "ENDED", "ended_by_controller")
	w.refusedTunnel(w.host, of(id), 409)
	if got := w.refusedTunnel(stranger, of(id), 404); got != notYours {
		t.Fatalf("a stranger learns that the session ended: %s", got)
	}
}

func TestATunnelTakesOnlyBinaryMessagesOfItsSize(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	host, ctrl := w.openTunnel(w.host, id, 1), w.openTunnel(w.ctrl, id, 1)
	largest := bytes.Repeat([]byte("x"), 40*1024)
	sendTunnel(t, host, largest)
	expectTunnel(t, ctrl, largest)

	// The other end is told to begin again.
	sendTunnel(t, host, append(largest, 'x'))
	closedWith(t, host, websocket.StatusMessageTooBig)
	closedWith(t, ctrl, 4001)

	host, ctrl = w.openTunnel(w.host, id, 2), w.openTunnel(w.ctrl, id, 2)
	if err := ctrl.Write(context.Background(), websocket.MessageText, []byte("text")); err != nil {
		t.Fatal(err)
	}
	closedWith(t, ctrl, websocket.StatusPolicyViolation)
	closedWith(t, host, 4001)
}

// Every tunnel has new keys, so both ends must always be of the same one.
func TestOldAndNewTunnelsNeverMix(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")

	// One end goes: the other one goes too.
	host, ctrl := w.openTunnel(w.host, id, 1), w.openTunnel(w.ctrl, id, 1)
	passes(t, host, ctrl)
	host.CloseNow() //nolint:errcheck
	closedWith(t, ctrl, 4001)

	// One end is back while the other's old connection still looks open.
	host, ctrl = w.openTunnel(w.host, id, 2), w.openTunnel(w.ctrl, id, 2)
	passes(t, host, ctrl)
	newCtrl := w.openTunnel(w.ctrl, id, 3)
	closedWith(t, host, 4001)
	closedWith(t, ctrl, 4001)
	// The other's connection for the old tunnel was still on its way.
	closedWith(t, w.openTunnel(w.host, id, 2), 4001)
	newHost := w.openTunnel(w.host, id, 3)
	passes(t, newHost, newCtrl)

	// An end that waits in an old tunnel never meets one of a newer.
	waiting := w.openTunnel(w.host, id, 4)
	closedWith(t, newHost, 4001)
	closedWith(t, newCtrl, 4001)
	newCtrl = w.openTunnel(w.ctrl, id, 5)
	closedWith(t, waiting, 4001)

	// The same device once more, for the same tunnel: the new connection is the one that counts.
	again := w.openTunnel(w.ctrl, id, 5)
	closedWith(t, newCtrl, 4001)
	passes(t, w.openTunnel(w.host, id, 5), again)
}

func TestTheEndOfASessionCutsItsTunnel(t *testing.T) {
	w := newWorld(t)
	tunnel := func() (id string, ends []*websocket.Conn) {
		t.Helper()
		id = w.connected()
		ends = []*websocket.Conn{w.openTunnel(w.host, id, 1), w.openTunnel(w.ctrl, id, 1)}
		passes(t, ends[0], ends[1])
		return id, ends
	}
	cut := func(ends []*websocket.Conn) {
		t.Helper()
		begun := time.Now()
		for _, ws := range ends {
			closedWith(t, ws, 4002)
		}
		// It is 1 s at most, also for an end that does not answer.
		if took := time.Since(begun); took > 4*time.Second {
			t.Fatalf("it took %v", took)
		}
	}

	// An end that was not stored in the end cuts nothing.
	id, ends := tunnel()
	failed := errors.New("no")
	if err := w.hn.s.inTx(context.Background(), func(tx pgx.Tx, out *outbox) error {
		sess, err := w.hn.s.lockSession(context.Background(), tx, uuid.MustParse(id))
		if err != nil {
			return err
		}
		if err := w.hn.s.finish(context.Background(), tx, out, sess, "ENDED", "ended_by_host", auditEntry{}); err != nil {
			return err
		}
		return failed
	}); !errors.Is(err, failed) {
		t.Fatal(err)
	}
	passes(t, ends[0], ends[1])

	// Stop.
	w.host.send("session.end", id, map[string]any{})
	cut(ends)
	w.ended(id, "ENDED", "ended_by_host")

	// One end stops renewing its lease.
	id, ends = tunnel()
	w.hn.advance(leaseDuration - time.Second)
	w.host.send("lease.renew", id, map[string]any{})
	w.host.expect("lease.renewed")
	w.hn.advance(time.Second)
	w.sweep()
	cut(ends)
	w.ended(id, "FAILED", "lease_expired")

	// The right is taken away.
	id, ends = tunnel()
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{}}, 200)
	cut(ends)
	w.ended(id, "REVOKED", "membership_changed")
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{map[string]any{"user_id": w.techID, "capabilities": []string{"view"}}}}, 200)

	// An end that still waits for the other.
	id = w.connected()
	waiting := w.openTunnel(w.host, id, 1)
	w.owner.do("POST", "/sessions/"+id+"/end", nil, 200)
	cut([]*websocket.Conn{waiting})
	w.ended(id, "REVOKED", "ended_by_admin")

	// The computer is removed.
	id, ends = tunnel()
	w.owner.do("DELETE", "/devices/"+w.host.dev.id, nil, 204)
	cut(ends)
	if got := w.state(id); got["state"] != "REVOKED" {
		t.Fatalf("session is %v", got["state"])
	}

	w.noTunnels()
}

// A connection that was let in just before the session ended, and is not known yet when the end
// cuts the tunnel, must not stay behind.
func TestATunnelThatComesTooLateIsCut(t *testing.T) {
	w := newWorld(t)
	id := w.connected()
	w.hn.s.tunnels.mu.Lock() // holds the new connection back
	late := w.openTunnel(w.host, id, 1)
	w.endUnheard(id) // it found no tunnel to cut
	w.hn.s.tunnels.mu.Unlock()
	closedWith(t, late, 4002)
	w.noTunnels()
}

// endUnheard ends a session in the database, and nothing that should follow happens.
func (w *world) endUnheard(id string) {
	w.hn.t.Helper()
	ctx := context.Background()
	var out outbox
	if err := w.hn.s.tx(ctx, func(tx pgx.Tx) error {
		sess, err := w.hn.s.lockSession(ctx, tx, uuid.MustParse(id))
		if err != nil {
			return err
		}
		return w.hn.s.finish(ctx, tx, &out, sess, "ENDED", "ended_by_host", auditEntry{})
	}); err != nil {
		w.hn.t.Fatal(err)
	}
}

// When the answer to a commit is lost, the session has ended and the server does not know it.
func TestTheSweepCutsATunnelWhoseSessionEndedUnheard(t *testing.T) {
	w := newWorld(t)
	id := w.connected()
	host, ctrl := w.openTunnel(w.host, id, 1), w.openTunnel(w.ctrl, id, 1)
	w.sweep()
	passes(t, host, ctrl)
	w.endUnheard(id)
	w.sweep()
	closedWith(t, host, 4002)
	closedWith(t, ctrl, 4002)
	w.noTunnels()
}

// noTunnels waits until the server holds none any more.
func (w *world) noTunnels() {
	w.hn.t.Helper()
	for begun := time.Now(); ; time.Sleep(10 * time.Millisecond) {
		w.hn.s.tunnels.mu.Lock()
		left := len(w.hn.s.tunnels.open)
		w.hn.s.tunnels.mu.Unlock()
		if left == 0 {
			return
		}
		if time.Since(begun) > patience {
			w.hn.t.Fatalf("%d tunnels are left", left)
		}
	}
}

// pipes is a network without any memory: a byte is sent once the other side reads it. So what a
// sender gets rid of is what the server holds. The system's buffers would hide that.
type pipes struct {
	arriving chan net.Conn
	done     chan struct{}
	once     sync.Once
}

type pipeEnd struct {
	net.Conn
	once   sync.Once
	closed chan struct{}
}

func (p *pipeEnd) Close() error {
	p.once.Do(func() { close(p.closed) })
	return p.Conn.Close()
}

func (p *pipeEnd) RemoteAddr() net.Addr { return &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1), Port: 1} }

func (p *pipes) Accept() (net.Conn, error) {
	select {
	case c := <-p.arriving:
		return c, nil
	case <-p.done:
		return nil, net.ErrClosed
	}
}

func (p *pipes) Close() error {
	p.once.Do(func() { close(p.done) })
	return nil
}

func (p *pipes) Addr() net.Addr { return &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1), Port: 80} }

// overPipes opens both ends of a tunnel over pipes and gives the server's side of the controller's.
func (w *world) overPipes(id string) (host, ctrl *websocket.Conn, server *pipeEnd) {
	w.hn.t.Helper()
	network := &pipes{arriving: make(chan net.Conn), done: make(chan struct{})}
	srv := httptest.NewUnstartedServer(w.hn.h)
	srv.Listener.Close() //nolint:errcheck
	srv.Listener = network
	srv.Start()
	w.hn.t.Cleanup(srv.Close)
	w.srv = srv
	open := func(e *endpoint) *websocket.Conn {
		client := &http.Client{Transport: &http.Transport{DialContext: func(context.Context, string, string) (net.Conn, error) {
			near, far := net.Pipe()
			server = &pipeEnd{Conn: far, closed: make(chan struct{})}
			network.arriving <- server
			return near, nil
		}}}
		ws, _, err := w.dialTunnel(e, "session="+id+"&n=1", client)
		if err != nil {
			w.hn.t.Fatalf("tunnel over a pipe: %v", err)
		}
		return ws
	}
	host = open(w.host)
	ctrl = open(w.ctrl)
	return host, ctrl, server
}

// closing reads until the connection is closed, in the background, and gives the code.
func closing(ws *websocket.Conn) <-chan websocket.StatusCode {
	code := make(chan websocket.StatusCode, 1)
	go func() {
		for {
			if _, _, err := ws.Read(context.Background()); err != nil {
				code <- websocket.CloseStatus(err)
				return
			}
		}
	}()
	return code
}

func TestASlowReaderSlowsTheSender(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	host, ctrl, server := w.overPipes(id)
	hostClosed := closing(host)
	data := bytes.Repeat([]byte("x"), 32*1024)
	const mostHeld = 4
	var sent atomic.Int64
	go func() {
		for host.Write(context.Background(), websocket.MessageBinary, data) == nil {
			sent.Add(1)
		}
	}()
	const taken = 20
	for i := range taken {
		time.Sleep(20 * time.Millisecond) // time to send too much
		expectTunnel(t, ctrl, data)
		if n := sent.Load(); n > int64(i+1+mostHeld) {
			t.Fatalf("%d messages were sent when %d were read", n, i+1)
		}
	}

	// From here on it takes nothing.
	begun := time.Now()
	select {
	case <-server.closed:
	case <-time.After(tunnelStall + patience):
		t.Fatal("a reader that takes nothing stayed connected")
	}
	if held := time.Since(begun); held < tunnelStall-2*time.Second {
		t.Fatalf("the reader was cut after %v", held)
	}
	if n := sent.Load(); n > taken+mostHeld {
		t.Fatalf("%d messages were sent when %d were read", n, taken)
	}
	select {
	case code := <-hostClosed:
		if code != 4001 {
			t.Fatalf("the sender was closed with %d", code)
		}
	case <-time.After(patience):
		t.Fatal("the sender stayed connected")
	}
	w.noTunnels()
}

// The end of a session does not wait for an end that takes nothing.
func TestAFullConnectionIsCutAtOnce(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	host, _, server := w.overPipes(id)
	hostClosed := closing(host)
	sendTunnel(t, host, []byte("nobody takes this"))
	w.owner.do("POST", "/sessions/"+id+"/end", nil, 200)
	begun := time.Now()
	select {
	case <-server.closed:
		// It is 1 s. The WebSocket library alone would take 5 s.
		if took := time.Since(begun); took > 4*time.Second {
			t.Fatalf("it took %v", took)
		}
	case <-time.After(patience):
		t.Fatal("it stayed connected")
	}
	if code := <-hostClosed; code != 4002 {
		t.Fatalf("the other end was closed with %d", code)
	}
}

// loneEnds is a server where each connection is an end that waits alone, with its own times for pings.
func loneEnds(t *testing.T, every, stall time.Duration) func(*websocket.DialOptions) (*websocket.Conn, *tunnelEnd) {
	t.Helper()
	ends := make(chan *tunnelEnd, 1)
	srv := httptest.NewServer(http.HandlerFunc(func(rw http.ResponseWriter, r *http.Request) {
		ws, conn, err := acceptTunnel(rw, r, nil)
		if err != nil {
			t.Error(err)
			return
		}
		e := newTunnelEnd(ws, conn, "host", 1)
		ends <- e
		go e.keepAlive(every, stall)
		e.pass(context.Background())
		e.cut(closeBeginAgain, "")
		<-e.closed
	}))
	t.Cleanup(srv.Close)
	return func(options *websocket.DialOptions) (*websocket.Conn, *tunnelEnd) {
		t.Helper()
		ws, _, err := websocket.Dial(context.Background(), srv.URL, options)
		if err != nil {
			t.Fatal(err)
		}
		e := <-ends
		t.Cleanup(func() {
			ws.CloseNow() //nolint:errcheck
			e.cut(closeBeginAgain, "")
		})
		return ws, e
	}
}

func TestAnEndThatIsGoneIsNoticed(t *testing.T) {
	const stall = 3 * time.Second
	open := loneEnds(t, 50*time.Millisecond, stall)
	noticed := func(e *tunnelEnd, what string) {
		t.Helper()
		select {
		case <-e.gone:
		case <-time.After(patience):
			t.Fatalf("%s stayed connected", what)
		}
	}
	// This one is quiet but there: reading answers the pings.
	quiet, there := open(nil)
	closing(quiet)
	// This one never answers.
	_, dead := open(nil)
	noticed(dead, "an end that answers no ping")
	// This one goes while the server holds a message of it and so does not read any further.
	ws, left := open(nil)
	sendTunnel(t, ws, []byte("for the other end"))
	for begun := time.Now(); left.waiting.Load() != 0 && time.Since(begun) < patience; {
		time.Sleep(10 * time.Millisecond)
	}
	ws.CloseNow() //nolint:errcheck
	noticed(left, "an end that left while its message waited")
	select {
	case <-there.gone:
		t.Fatal("an end that answers was cut")
	case <-time.After(stall + time.Second):
	}
}

// The library cuts a connection that does not take a ping in 5 s. So a ping must not be the thing
// that waits behind messages an end is slow to take: it goes only when nothing else did for long.
func TestAPingIsOnlySentWhenNothingElseIs(t *testing.T) {
	const every = 3 * time.Second
	open := loneEnds(t, every, tunnelStall)
	var pings atomic.Int64
	ws, e := open(&websocket.DialOptions{OnPingReceived: func(context.Context, []byte) bool {
		pings.Add(1)
		return true
	}})
	closing(ws)
	for begun := time.Now(); time.Since(begun) < 2*every+time.Second; time.Sleep(20 * time.Millisecond) {
		if err := e.send(context.Background(), []byte("picture")); err != nil {
			t.Fatal(err)
		}
	}
	if n := pings.Load(); n != 0 {
		t.Fatalf("%d pings between the messages", n)
	}
	for begun := time.Now(); pings.Load() == 0; time.Sleep(20 * time.Millisecond) {
		if time.Since(begun) > patience {
			t.Fatal("no ping came when it was quiet")
		}
	}
}

func TestTheOfferOfATunnelIsPassedOn(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	binding := map[string]any{"v": 1, "device_id": w.host.dev.id, "nonce": "bm9uY2U", "signature": "c2ln"}
	offer := map[string]any{"n": 1, "key": "b2ZmZXI", "binding": binding}
	w.host.send("tunnel.offer", id, offer)
	if m := w.ctrl.expect("tunnel.offer"); m.SessionID != id || m.Payload["key"] != "b2ZmZXI" || m.Payload["binding"].(map[string]any)["signature"] != "c2ln" {
		t.Fatalf("the offer arrived as %v", m.Payload)
	}
	w.host.expectState("NEGOTIATING")

	// It waits for a device that is away for a moment.
	w.away(w.host)
	w.ctrl.send("tunnel.answer", id, map[string]any{"n": 1, "key": "YW5zd2Vy", "binding": binding})
	w.ctrl.quiet()
	w.host.dial(w.srv)
	w.host.expect("hello")
	w.host.expect("session.authorized")
	if m := w.host.expect("tunnel.answer"); m.Payload["key"] != "YW5zd2Vy" {
		t.Fatalf("the answer arrived as %v", m.Payload)
	}

	w.ctrl.refused("INVALID", "tunnel.answer", id, "text")
	stranger := w.hn.connect(w.srv, w.hn.enroll(w.owner, w.group))
	stranger.refused("NOT_FOUND", "tunnel.offer", id, offer)
	w.ctrl.quiet()
}

func TestTheRouteFollowsWhatBothEndsReport(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	w.ctrl.send("rtc.hello", id, map[string]any{"nonce": "bm9uY2U"})
	w.host.expect("rtc.hello")
	say := func(e *endpoint, report map[string]any) {
		t.Helper()
		e.send("rtc.state", id, report)
		// The answer to this comes after the report was stored.
		e.send("lease.renew", id, map[string]any{})
		e.expect("lease.renewed")
	}
	connected := func(e *endpoint, route string) {
		t.Helper()
		say(e, map[string]any{"state": "connected", "route": route})
	}
	is := func(want string) {
		t.Helper()
		if got := w.state(id); got["route"] != want || got["state"] != "CONNECTED" {
			t.Fatalf("session is %v by %v, want %s", got["state"], got["route"], want)
		}
	}
	counted := func(want string) {
		t.Helper()
		if got := fmt.Sprint(w.owner.do("GET", "/overview", nil, 200).body["sessions"]); got != want {
			t.Fatalf("overview: %s, want %s", got, want)
		}
	}
	found := func(route string, want int) {
		t.Helper()
		if n := len(w.owner.do("GET", "/sessions?route="+route, nil, 200).body["items"].([]any)); n != want {
			t.Fatalf("%d sessions with route %s, want %d", n, route, want)
		}
	}
	connected(w.host, "server")
	connected(w.ctrl, "server")
	is("server")
	counted("map[active:1 direct:0 relay:0 server:1 waiting:0]")
	found("server", 1)

	// It moves to WebRTC. An end that says "direct" may only not know better, so one end that says
	// "relay" is enough, whoever speaks last.
	connected(w.ctrl, "relay")
	connected(w.host, "direct")
	is("relay")
	counted("map[active:1 direct:0 relay:1 server:0 waiting:0]")
	connected(w.ctrl, "direct")
	is("direct")
	connected(w.host, "direct")
	connected(w.ctrl, "relay")
	is("relay")

	// From the relay to a direct connection.
	connected(w.host, "relay")
	connected(w.ctrl, "direct")
	is("relay")
	connected(w.host, "direct")
	is("direct")
	counted("map[active:1 direct:1 relay:0 server:0 waiting:0]")

	// To the server and back. What the other end said of the server counts for nothing then.
	connected(w.ctrl, "server")
	is("server")
	connected(w.host, "server")
	connected(w.ctrl, "direct")
	is("direct")
	found("server", 0)

	// What an end said before its connection broke counts no longer.
	connected(w.ctrl, "relay")
	say(w.ctrl, map[string]any{"state": "reconnecting"})
	if got := w.state(id); got["route"] != "relay" || got["state"] != "RECONNECTING" {
		t.Fatalf("session is %v by %v", got["state"], got["route"])
	}
	connected(w.host, "direct")
	connected(w.ctrl, "direct")
	is("direct")

	// The word for old sessions is none that an endpoint can report.
	w.ctrl.refused("INVALID", "rtc.state", id, map[string]any{"state": "connected", "route": "gateway"})
}
