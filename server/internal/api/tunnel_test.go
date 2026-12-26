package api

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/guac"
)

// fakeGuacd plays guacd: it takes the handshake, remembers what it was told to connect to,
// and afterwards records what reaches it and sends what a test tells it to.
type fakeGuacd struct {
	ln net.Listener

	mu         sync.Mutex
	connect    map[string]string // the settings of the last handshake, by name
	received   []string          // opcodes that arrived after the handshake
	conn       net.Conn
	dials      int
	refuse     string // sent in place of "ready", then the connection is closed
	afterReady string // sent right after "ready"
	thenClose  bool   // close right after afterReady
}

var fakeArgs = []string{"VERSION_1_5_0", "hostname", "port", "username", "password", "domain", "security", "ignore-cert",
	"read-only", "disable-copy", "disable-paste", "enable-drive"}

// firstPicture is what a real guacd sends once the remote screen is there.
var firstPicture = guac.Encode("size", "0", "1024", "768") + guac.Encode("sync", "1000")

func newFakeGuacd(t *testing.T) *fakeGuacd {
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	f := &fakeGuacd{ln: ln, afterReady: firstPicture}
	t.Cleanup(func() { ln.Close() })
	go func() {
		for {
			conn, err := ln.Accept()
			if err != nil {
				return
			}
			go f.serve(conn)
		}
	}()
	return f
}

func (f *fakeGuacd) serve(conn net.Conn) {
	defer conn.Close()
	f.mu.Lock()
	f.dials++
	f.mu.Unlock()
	reader := guac.NewReader(conn, 1<<16)
	if _, parts, err := reader.Next(); err != nil || parts[0] != "select" {
		return
	}
	io.WriteString(conn, guac.Encode(append([]string{"args"}, fakeArgs...)...)) //nolint:errcheck
	for {
		_, parts, err := reader.Next()
		if err != nil {
			return
		}
		if parts[0] != "connect" {
			continue
		}
		f.mu.Lock()
		f.connect = map[string]string{}
		for i, name := range fakeArgs {
			if i+1 < len(parts) {
				f.connect[name] = parts[i+1]
			}
		}
		f.received, f.conn = nil, conn
		refuse, after, closing := f.refuse, f.afterReady, f.thenClose
		f.mu.Unlock()
		if refuse != "" {
			io.WriteString(conn, refuse) //nolint:errcheck
			return
		}
		io.WriteString(conn, guac.Encode("ready", "$fake")+after) //nolint:errcheck
		if closing {
			return
		}
		break
	}
	for {
		_, parts, err := reader.Next()
		if err != nil {
			return
		}
		f.mu.Lock()
		f.received = append(f.received, parts[0])
		f.mu.Unlock()
	}
}

func (f *fakeGuacd) arg(name string) string {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.connect[name]
}

func (f *fakeGuacd) saw(opcode string) bool {
	f.mu.Lock()
	defer f.mu.Unlock()
	for _, got := range f.received {
		if got == opcode {
			return true
		}
	}
	return false
}

func (f *fakeGuacd) dialed() int {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.dials
}

// send writes to the browser's side as guacd would; hangUp closes guacd's end.
func (f *fakeGuacd) send(raw string) {
	f.mu.Lock()
	defer f.mu.Unlock()
	io.WriteString(f.conn, raw) //nolint:errcheck
}

func (f *fakeGuacd) hangUp() {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.conn.Close()
}

// gatewayWorld is a server with a fake guacd, a group whose policy allows what RDP and VNC
// computers need, and one RDP computer with a stored sign-in.
type gatewayWorld struct {
	t        *testing.T
	hn       *harness
	srv      *httptest.Server
	guacd    *fakeGuacd
	owner    *client
	secret   string
	group    string
	policy   string
	device   string
	seen     bytes.Buffer // everything a browser was sent over a tunnel
	mu       sync.Mutex
	silent   bool       // the computer does not answer
	answered netip.Addr // the address that answered last
}

func newGatewayWorld(t *testing.T) *gatewayWorld {
	hn := newHarness(t)
	g := &gatewayWorld{t: t, hn: hn, srv: hn.wsServer(), guacd: newFakeGuacd(t)}
	hn.s.cfg.Guacd = g.guacd.ln.Addr().String()
	// The test computers do not exist, so the check that a computer answers is played too.
	hn.s.reach = func(_ context.Context, addrs []netip.Addr, _ int) (netip.Addr, error) {
		g.mu.Lock()
		defer g.mu.Unlock()
		if g.silent {
			return netip.Addr{}, errors.New("no answer")
		}
		g.answered = addrs[len(addrs)-1]
		return g.answered, nil
	}
	g.owner, g.secret, _ = hn.owner()
	body := policyBody("Remote")
	body["allowed_capabilities"] = []string{"view", "control", "clipboard"}
	body["unattended_allowed"] = true
	g.policy = g.owner.do("POST", "/policies", body, 201).body["id"].(string)
	g.group = g.owner.do("POST", "/groups", map[string]any{"name": "Office", "policy_id": g.policy}, 201).body["id"].(string)
	g.device = g.owner.do("POST", "/devices", rdpBody(g.group), 201).body["id"].(string)
	return g
}

func (g *gatewayWorld) quiet(silent bool) {
	g.mu.Lock()
	g.silent = silent
	g.mu.Unlock()
}

// setPolicy changes the group's policy. That ends the sessions running under it.
func (g *gatewayWorld) setPolicy(change map[string]any) {
	g.t.Helper()
	var revision float64
	for _, item := range g.owner.do("GET", "/policies", nil, 200).body["items"].([]any) {
		if p := item.(map[string]any); p["id"] == g.policy {
			revision = p["revision"].(float64)
		}
	}
	body := policyBody("Remote")
	body["allowed_capabilities"] = []string{"view", "control", "clipboard"}
	body["unattended_allowed"] = true
	for k, v := range change {
		body[k] = v
	}
	g.owner.header = map[string]string{"If-Match": strconv.Itoa(int(revision))}
	g.owner.do("PATCH", "/policies/"+g.policy, body, 200)
	g.owner.header = nil
}

func (g *gatewayWorld) ask(c *client, want int, extra map[string]any) response {
	g.t.Helper()
	body := map[string]any{"device_id": g.device, "capabilities": []string{"view", "control", "clipboard"}}
	for k, v := range extra {
		body[k] = v
	}
	return c.do("POST", "/sessions", body, want)
}

func (g *gatewayWorld) dial(c *client, session string) (*websocket.Conn, *http.Response, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	header := http.Header{}
	if c.cookie != "" {
		header.Set("Cookie", cookieName+"="+c.cookie)
	}
	return websocket.Dial(ctx, "ws"+strings.TrimPrefix(g.srv.URL, "http")+"/ws/v1/gateway/"+session+"?width=1280&height=720&dpi=96",
		&websocket.DialOptions{Subprotocols: []string{"guacamole"}, HTTPHeader: header})
}

func (g *gatewayWorld) tunnel(c *client, session string) *websocket.Conn {
	g.t.Helper()
	ws, _, err := g.dial(c, session)
	if err != nil {
		g.t.Fatalf("tunnel: %v", err)
	}
	g.t.Cleanup(func() { ws.CloseNow() }) //nolint:errcheck
	return ws
}

// read takes messages from the tunnel until one holds an instruction with this opcode, and
// returns that instruction. Everything read is kept in g.seen.
func (g *gatewayWorld) read(ws *websocket.Conn, opcode string) []string {
	g.t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	for {
		_, data, err := ws.Read(ctx)
		if err != nil {
			g.t.Fatalf("waiting for %q: %v", opcode, err)
		}
		g.seen.Write(data)
		reader := guac.NewReader(bytes.NewReader(data), 1<<20)
		for {
			_, parts, err := reader.Next()
			if err != nil {
				break
			}
			if parts[0] == opcode {
				return parts
			}
		}
	}
}

// closed waits for the server to close the tunnel.
func (g *gatewayWorld) closed(ws *websocket.Conn) {
	g.t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	for {
		_, data, err := ws.Read(ctx)
		if err != nil {
			if ctx.Err() != nil {
				g.t.Fatal("the tunnel stayed open")
			}
			return
		}
		g.seen.Write(data)
	}
}

func (g *gatewayWorld) write(ws *websocket.Conn, raw string) {
	g.t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if err := ws.Write(ctx, websocket.MessageText, []byte(raw)); err != nil {
		g.t.Fatalf("write: %v", err)
	}
}

func (g *gatewayWorld) session(id string) map[string]any {
	g.t.Helper()
	return g.owner.do("GET", "/sessions/"+id, nil, 200).body
}

// until waits for something that happens on another goroutine.
func (g *gatewayWorld) until(what string, done func() bool) {
	g.t.Helper()
	for deadline := time.Now().Add(5 * time.Second); time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		if done() {
			return
		}
	}
	g.t.Fatalf("never happened: %s", what)
}

func (g *gatewayWorld) ended(id, state, reason, detail string) {
	g.t.Helper()
	g.until(id+" becomes "+state, func() bool { return g.session(id)["state"] == state })
	s := g.session(id)
	got := fmt.Sprint(s["end_reason"], "/", s["end_detail"])
	if got != fmt.Sprint(reason, "/", any(detail)) && !(detail == "" && got == reason+"/<nil>") {
		g.t.Fatalf("session ended as %s, want %s/%s", got, reason, detail)
	}
}

// connected opens a session as the owner and waits for the first picture.
func (g *gatewayWorld) connected() (string, *websocket.Conn) {
	g.t.Helper()
	id := g.ask(g.owner, 201, nil).body["id"].(string)
	ws := g.tunnel(g.owner, id)
	g.read(ws, "sync")
	g.until("connected", func() bool { return g.session(id)["state"] == "CONNECTED" })
	return id, ws
}

// withTOTP sets up two-step sign-in for a member and gives a fresh proof.
func (hn *harness) withTOTP(c *client) string {
	hn.t.Helper()
	secret := c.do("POST", "/account/totp/setup", nil, 200).body["secret"].(string)
	c.do("POST", "/account/totp/confirm", map[string]any{"code": hn.totp(secret)}, 200)
	hn.stepUp(c, secret)
	return secret
}

func TestGatewaySessionConnectsWithTheStoredSignIn(t *testing.T) {
	g := newGatewayWorld(t)
	res := g.ask(g.owner, 201, nil)
	id := res.body["id"].(string)
	if res.body["state"] != "AUTHORIZED" || res.body["route"] != "gateway" || res.body["unattended"] != true || res.body["controller_platform"] != "browser" {
		t.Fatalf("new session: %v", res.body)
	}
	if _, has := res.body["controller_device_id"]; has {
		t.Fatal("a gateway session has no controller device")
	}
	if fmt.Sprint(res.body["granted_capabilities"]) != "[view control clipboard]" {
		t.Fatalf("granted: %v", res.body["granted_capabilities"])
	}

	ws := g.tunnel(g.owner, id)
	// The tunnel names itself first, as guacamole-common-js expects.
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	_, first, err := ws.Read(ctx)
	if err != nil || string(first) != guac.Encode("", id) {
		t.Fatalf("first message: %q %v", first, err)
	}
	g.read(ws, "sync")
	want := map[string]string{"hostname": "192.0.2.10", "port": "3389", "username": "frontdesk-user", "password": rdpPassword, "security": "any",
		"ignore-cert": "true", "read-only": "", "disable-copy": "", "disable-paste": "", "enable-drive": "", "VERSION_1_5_0": "VERSION_1_5_0"}
	for name, value := range want {
		if got := g.guacd.arg(name); got != value {
			t.Errorf("guacd was told %s=%q, want %q", name, got, value)
		}
	}
	g.until("connected", func() bool { return g.session(id)["state"] == "CONNECTED" })
	if s := g.session(id); s["connected_at"] == nil || s["route"] != "gateway" {
		t.Fatalf("connected session: %v", s)
	}
	if d := g.owner.do("GET", "/devices/"+g.device, nil, 200).body; d["status"] != "BUSY" {
		t.Fatalf("the computer is %v while someone is connected", d["status"])
	}

	// Keys and pointer pass. The tunnel's own ping is answered by the server and never
	// reaches guacd. What a browser has no business sending is dropped, and the session
	// goes on.
	g.write(ws, guac.Encode("key", "65", "1")+guac.Encode("mouse", "10", "20", "0"))
	g.write(ws, guac.Encode("", "ping", "1700000000000"))
	if pong := g.read(ws, ""); len(pong) != 3 || pong[1] != "ping" || pong[2] != "1700000000000" {
		t.Fatalf("ping answer: %q", pong)
	}
	for _, bad := range []string{guac.Encode("connect", "x"), guac.Encode("select", "ssh"), guac.Encode("file", "1", "text/plain", "a.txt"),
		guac.Encode("pipe", "1", "text/plain", "p"), guac.Encode("argv", "1", "text/plain", "password"), "not an instruction"} {
		g.write(ws, bad)
	}
	g.write(ws, guac.Encode("sync", "1000"))
	g.until("guacd gets the sync", func() bool { return g.guacd.saw("sync") })
	for _, op := range []string{"key", "mouse"} {
		if !g.guacd.saw(op) {
			t.Errorf("%s did not reach guacd", op)
		}
	}
	for _, op := range []string{"connect", "select", "file", "pipe", "argv", ""} {
		if g.guacd.saw(op) {
			t.Errorf("%q reached guacd", op)
		}
	}
	// What guacd sends reaches the browser as it is.
	g.guacd.send(guac.Encode("name", "Front desk"))
	if name := g.read(ws, "name"); name[1] != "Front desk" {
		t.Fatalf("name: %q", name)
	}

	ws.Close(websocket.StatusNormalClosure, "") //nolint:errcheck
	g.ended(id, "ENDED", "ended_by_controller", "")

	// The sign-in never went to the browser, and is in no answer or audit line.
	audit := g.owner.do("GET", "/audit", nil, 200).raw
	for name, raw := range map[string][]byte{"tunnel": g.seen.Bytes(), "request": res.raw, "audit": audit} {
		if bytes.Contains(raw, []byte(rdpPassword)) || bytes.Contains(raw, []byte("frontdesk-user")) {
			t.Errorf("the sign-in is in the %s", name)
		}
	}
	for _, event := range []string{"session.gateway", "session.connected", "session.ended"} {
		if !bytes.Contains(audit, []byte(event)) {
			t.Errorf("no %s in the audit log", event)
		}
	}
	// The computer is free again.
	g.ask(g.owner, 201, nil)
}

func TestGatewayWhoMayConnect(t *testing.T) {
	g := newGatewayWorld(t)
	// A fresh server's own group lets its owner control a first computer at once.
	for _, item := range g.owner.do("GET", "/policies", nil, 200).body["items"].([]any) {
		if p := item.(map[string]any); p["id"] != g.policy {
			if p["unattended_allowed"] != true || fmt.Sprint(p["allowed_capabilities"]) != "[view control clipboard files browse audio]" {
				t.Fatalf("the first policy: %v", p)
			}
		}
	}

	tech, techID := g.hn.member(g.owner, "tina", "technician")
	outsider, _ := g.hn.member(g.owner, "olaf", "technician")
	g.owner.do("PUT", "/groups/"+g.group+"/members", map[string]any{"items": []any{
		map[string]any{"user_id": techID, "capabilities": []string{"view", "control"}}}}, 200)

	// Nobody at the computer is asked, so the person asking must use two-step sign-in.
	if res := g.ask(tech, 403, nil); res.code() != "MFA_REQUIRED" {
		t.Fatalf("no two-step: %s", res.code())
	}
	g.hn.withTOTP(tech)
	res := g.ask(tech, 201, nil)
	if fmt.Sprint(res.body["granted_capabilities"]) != "[view control]" {
		t.Fatalf("a member gets what the membership gives: %v", res.body["granted_capabilities"])
	}
	// One connection at a time.
	g.hn.stepUp(g.owner, g.secret)
	if busy := g.ask(g.owner, 409, nil); busy.code() != "BUSY" {
		t.Fatalf("second connection: %s", busy.code())
	}
	tech.do("POST", "/sessions/"+res.body["id"].(string)+"/end", nil, 200)

	g.hn.withTOTP(outsider)
	g.ask(outsider, 404, nil)

	g.hn.advance(2 * time.Hour)
	if res := g.ask(g.owner, 403, nil); res.code() != "STEP_UP_REQUIRED" {
		t.Fatalf("old proof: %s", res.code())
	}
	g.hn.stepUp(g.owner, g.secret)
	g.setPolicy(map[string]any{"unattended_allowed": false})
	if res := g.ask(g.owner, 403, nil); res.code() != "UNATTENDED_NOT_ALLOWED" {
		t.Fatalf("policy without unattended access: %s", res.code())
	}
	// A sign-in for the computer cannot be sent along when one is stored, nor for an app device.
	g.setPolicy(nil)
	typed := map[string]any{"credentials": map[string]any{"username": "x", "password": "y"}}
	g.ask(g.owner, 400, typed)
	app := g.hn.enroll(g.owner, g.group)
	g.owner.do("POST", "/sessions", map[string]any{"device_id": app.id, "capabilities": []string{"view"}, "credentials": map[string]any{"username": "x", "password": "y"}}, 400)
}

func TestGatewayPolicyIsEnforcedByTheServer(t *testing.T) {
	g := newGatewayWorld(t)
	input := guac.Encode("key", "65", "1") + guac.Encode("mouse", "1", "2", "0") + guac.Encode("touch", "0", "1", "2", "1", "1", "0", "1", "1")
	text := guac.Encode("clipboard", "1", "text/plain") + guac.Encode("blob", "1", "aGk=") + guac.Encode("end", "1")

	// View only: guacd is told to ignore input, and the server lets none through either.
	g.setPolicy(map[string]any{"allowed_capabilities": []string{"view"}})
	id, ws := g.connected()
	if fmt.Sprint(g.session(id)["granted_capabilities"]) != "[view]" {
		t.Fatalf("granted: %v", g.session(id)["granted_capabilities"])
	}
	for name, value := range map[string]string{"read-only": "true", "disable-copy": "true", "disable-paste": "true"} {
		if got := g.guacd.arg(name); got != value {
			t.Errorf("view only: %s=%q", name, got)
		}
	}
	g.write(ws, input+text+guac.Encode("sync", "1"))
	g.until("guacd gets the sync", func() bool { return g.guacd.saw("sync") })
	for _, op := range []string{"key", "mouse", "touch", "clipboard", "blob", "end"} {
		if g.guacd.saw(op) {
			t.Errorf("view only: %s reached guacd", op)
		}
	}

	// Control without clipboard. Changing the policy ended the first session.
	g.setPolicy(map[string]any{"allowed_capabilities": []string{"view", "control"}})
	g.closed(ws)
	g.ended(id, "REVOKED", "policy_changed", "")
	_, ws = g.connected()
	for name, value := range map[string]string{"read-only": "", "disable-copy": "true", "disable-paste": "true"} {
		if got := g.guacd.arg(name); got != value {
			t.Errorf("no clipboard: %s=%q", name, got)
		}
	}
	g.write(ws, input+text+guac.Encode("sync", "1"))
	g.until("guacd gets the sync", func() bool { return g.guacd.saw("sync") })
	if !g.guacd.saw("key") || !g.guacd.saw("mouse") || g.guacd.saw("clipboard") || g.guacd.saw("blob") {
		t.Errorf("no clipboard: guacd received %v", g.guacd.received)
	}
}

// guacd calls a computer that is switched off a refused sign-in. The server finds out
// itself, before guacd is asked, and gives the true reason.
func TestGatewayComputerThatDoesNotAnswer(t *testing.T) {
	g := newGatewayWorld(t)
	g.quiet(true)
	id := g.ask(g.owner, 201, nil).body["id"].(string)
	g.closed(g.tunnel(g.owner, id))
	g.ended(id, "FAILED", "connection_failed", "unreachable")
	if n := g.guacd.dialed(); n != 0 {
		t.Fatalf("guacd was asked %d times about a computer that does not answer", n)
	}
	if !strings.Contains(g.seen.String(), "5.error,") || !strings.Contains(g.seen.String(), "3.519;") {
		t.Fatalf("the browser was not told: %q", g.seen.String())
	}
	// It answers again: guacd is given the address that answered.
	g.quiet(false)
	id = g.ask(g.owner, 201, nil).body["id"].(string)
	ws := g.tunnel(g.owner, id)
	g.until("connected", func() bool { return g.session(id)["state"] == "CONNECTED" })
	g.mu.Lock()
	answered := g.answered
	g.mu.Unlock()
	if !answered.IsValid() || g.guacd.arg("hostname") != answered.String() {
		t.Fatalf("guacd was sent to %q, the address that answered is %v", g.guacd.arg("hostname"), answered)
	}
	ws.Close(websocket.StatusNormalClosure, "")
}

// A VNC server gives guacd no reason when it turns a password down: guacd only says it could
// not connect. The server has just seen the computer answer, so it is the sign-in.
func TestGatewayVNCRefusalIsASignInProblem(t *testing.T) {
	g := newGatewayWorld(t)
	body := rdpBody(g.group)
	body["name"], body["connection"] = "Workshop Linux", "vnc"
	delete(body, "username")
	g.device = g.owner.do("POST", "/devices", body, 201).body["id"].(string)
	g.guacd.afterReady, g.guacd.thenClose = guac.Encode("error", "Unable to connect to VNC server.", "519"), true
	id := g.ask(g.owner, 201, nil).body["id"].(string)
	g.closed(g.tunnel(g.owner, id))
	g.ended(id, "FAILED", "connection_failed", "sign_in_refused")
	// That holds only for "could not connect" before the first picture. A computer that is
	// too slow, or that drops a running session, did not refuse a sign-in.
	g.guacd.afterReady = guac.Encode("error", "Timed out", "514")
	id = g.ask(g.owner, 201, nil).body["id"].(string)
	g.closed(g.tunnel(g.owner, id))
	g.ended(id, "FAILED", "connection_failed", "unreachable")
	g.guacd.afterReady, g.guacd.thenClose = firstPicture, false
	id, ws := g.connected()
	g.guacd.send(guac.Encode("error", "Connection lost", "519"))
	g.guacd.hangUp()
	g.closed(ws)
	g.ended(id, "ENDED", "ended_by_host", "unreachable")
}

// A browser hangs up as soon as it is told of an error, before guacd does. What is recorded
// is the error, not that the person left.
func TestGatewayErrorWinsOverTheBrowserLeaving(t *testing.T) {
	g := newGatewayWorld(t)
	g.guacd.afterReady = guac.Encode("error", "Unable to connect", "519")
	id := g.ask(g.owner, 201, nil).body["id"].(string)
	ws := g.tunnel(g.owner, id)
	g.read(ws, "error")
	ws.Close(websocket.StatusNormalClosure, "")
	g.ended(id, "FAILED", "connection_failed", "unreachable")
}

// A session can end in the instant its tunnel is being opened. Such a tunnel must not live
// on with nothing to stop it: it is cut when the computer shows its first picture.
func TestGatewayTunnelOnADeadSessionIsCut(t *testing.T) {
	g := newGatewayWorld(t)
	g.guacd.afterReady = ""
	id := g.ask(g.owner, 201, nil).body["id"].(string)
	ws := g.tunnel(g.owner, id)
	g.until("guacd is asked", func() bool { return g.guacd.arg("hostname") != "" })
	// Ended behind the tunnel's back, as if the end had slipped in between its two checks.
	if _, err := g.hn.s.db.Exec(context.Background(), `UPDATE sessions SET state='ENDED', end_reason='ended_by_admin', ended_at=now() WHERE id=$1`, id); err != nil {
		t.Fatal(err)
	}
	g.guacd.send(firstPicture)
	g.closed(ws)
	g.ended(id, "ENDED", "ended_by_admin", "")
}

// Swapping the group's policy, or moving the computer to another group, changes who may
// connect. Nobody at the computer can step in, so the open session ends.
func TestGatewayEndsWhenGroupOrPolicyIsSwapped(t *testing.T) {
	g := newGatewayWorld(t)
	other := g.owner.do("POST", "/groups", map[string]any{"name": "Workshop", "policy_id": g.policy}, 201).body["id"].(string)
	id, ws := g.connected()
	g.owner.do("PATCH", "/devices/"+g.device, map[string]any{"group_id": other}, 200)
	g.closed(ws)
	g.ended(id, "REVOKED", "policy_changed", "")

	strict := g.owner.do("POST", "/policies", policyBody("Strict"), 201).body["id"].(string)
	id, ws = g.connected()
	g.owner.do("PATCH", "/groups/"+other, map[string]any{"name": "Workshop", "policy_id": strict}, 200)
	g.closed(ws)
	g.ended(id, "REVOKED", "policy_changed", "")
	// The same policy again changes nothing for a session.
	g.owner.do("PATCH", "/groups/"+other, map[string]any{"name": "Workshop", "policy_id": g.policy}, 200)
	id, ws = g.connected()
	g.owner.do("PATCH", "/groups/"+other, map[string]any{"name": "Workshop 2", "policy_id": g.policy}, 200)
	g.owner.do("PATCH", "/devices/"+g.device, map[string]any{"name": "Renamed PC"}, 200)
	if state := g.session(id)["state"]; state != "CONNECTED" {
		t.Fatalf("a rename ended the session: %v", state)
	}
	ws.Close(websocket.StatusNormalClosure, "")
}

func TestGatewayFailuresAreNamed(t *testing.T) {
	g := newGatewayWorld(t)
	try := func() string {
		t.Helper()
		id := g.ask(g.owner, 201, nil).body["id"].(string)
		g.closed(g.tunnel(g.owner, id))
		return id
	}
	// guacd refuses before it is ready.
	g.guacd.refuse = guac.Encode("error", "Authentication failure", "769")
	g.ended(try(), "FAILED", "connection_failed", "sign_in_refused")
	// guacd is ready, then cannot reach the computer: there never was a picture.
	g.guacd.refuse, g.guacd.afterReady, g.guacd.thenClose = "", guac.Encode("error", "Unable to connect", "519"), true
	g.ended(try(), "FAILED", "connection_failed", "unreachable")
	// guacd goes away without a word.
	g.guacd.afterReady = ""
	g.ended(try(), "FAILED", "connection_failed", "gateway_failed")
	if d := g.owner.do("GET", "/devices/"+g.device, nil, 200).body; d["status"] != "GATEWAY" {
		t.Fatalf("after failures the computer is %v", d["status"])
	}

	// After the picture was there, the same things are an end, not a failure.
	g.guacd.afterReady, g.guacd.thenClose = firstPicture, false
	id, ws := g.connected()
	g.guacd.send(guac.Encode("error", "Another user connected", "521"))
	g.guacd.hangUp()
	g.closed(ws)
	g.ended(id, "ENDED", "ended_by_host", "taken_over")
	// The browser was told why before the tunnel closed.
	if !bytes.Contains(g.seen.Bytes(), []byte("Another user connected")) {
		t.Error("the error did not reach the browser")
	}
	id, ws = g.connected()
	g.guacd.hangUp()
	g.closed(ws)
	g.ended(id, "ENDED", "ended_by_host", "")

	// guacd itself is not there.
	real := g.hn.s.cfg.Guacd
	g.hn.s.cfg.Guacd = "127.0.0.1:1"
	g.ended(try(), "FAILED", "connection_failed", "gateway_failed")
	g.hn.s.cfg.Guacd = real

	// The address is checked again at every connection: one that became this server itself
	// is refused, and guacd is not even asked.
	before := g.guacd.dialed()
	if _, err := g.hn.s.db.Exec(context.Background(), `UPDATE devices SET gateway_host='127.0.0.1' WHERE id=$1`, g.device); err != nil {
		t.Fatal(err)
	}
	g.ended(try(), "FAILED", "connection_failed", "unreachable")
	if g.guacd.dialed() != before {
		t.Fatal("guacd was asked to connect to the server itself")
	}
}

func TestGatewayAskEachTime(t *testing.T) {
	g := newGatewayWorld(t)
	g.owner.do("PATCH", "/devices/"+g.device, map[string]any{"credentials": map[string]any{"username": "", "password": ""}}, 200)
	if res := g.ask(g.owner, 409, nil); res.code() != "CREDENTIALS_REQUIRED" {
		t.Fatalf("no sign-in: %s", res.code())
	}
	typed := map[string]any{"credentials": map[string]any{"username": "typed-user", "password": "typed-pass-77"}}
	res := g.ask(g.owner, 201, typed)
	id := res.body["id"].(string)
	ws := g.tunnel(g.owner, id)
	g.read(ws, "sync")
	if g.guacd.arg("username") != "typed-user" || g.guacd.arg("password") != "typed-pass-77" {
		t.Fatalf("guacd was told %q / %q", g.guacd.arg("username"), g.guacd.arg("password"))
	}
	ws.Close(websocket.StatusNormalClosure, "") //nolint:errcheck
	g.ended(id, "ENDED", "ended_by_controller", "")
	// It was kept for that one connection only: in no answer, and in no table.
	if bytes.Contains(res.raw, []byte("typed-pass-77")) || bytes.Contains(g.seen.Bytes(), []byte("typed-pass-77")) {
		t.Fatal("the typed password came back")
	}
	var found int
	if err := g.hn.s.db.QueryRow(context.Background(), `SELECT (SELECT count(*) FROM audit_events WHERE metadata::text LIKE '%typed-pass-77%')
		+ (SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL)`).Scan(&found); err != nil || found != 0 {
		t.Fatalf("stored somewhere: %d %v", found, err)
	}

	// A request whose tunnel is never opened gives up, and forgets the sign-in.
	id = g.ask(g.owner, 201, typed).body["id"].(string)
	if len(g.hn.s.tunnels.held) != 1 {
		t.Fatal("the sign-in was not kept for the tunnel")
	}
	g.hn.advance(21 * time.Second)
	if err := g.hn.s.sweep(context.Background()); err != nil {
		t.Fatal(err)
	}
	g.ended(id, "EXPIRED", "negotiation_timeout", "")
	if len(g.hn.s.tunnels.held) != 0 {
		t.Fatal("the sign-in outlived its session")
	}
}

func TestGatewayServerSideEnds(t *testing.T) {
	g := newGatewayWorld(t)
	// The owner ends it from the sessions list.
	id, ws := g.connected()
	g.owner.do("POST", "/sessions/"+id+"/end", nil, 200)
	g.closed(ws)
	g.ended(id, "ENDED", "ended_by_controller", "")

	// The time limit of the policy.
	id, ws = g.connected()
	g.hn.advance(3601 * time.Second)
	if err := g.hn.s.sweep(context.Background()); err != nil {
		t.Fatal(err)
	}
	g.closed(ws)
	g.ended(id, "ENDED", "max_duration", "")

	// A server that starts finds a session nobody is carrying any more.
	g.hn.stepUp(g.owner, g.secret)
	id = g.ask(g.owner, 201, nil).body["id"].(string)
	if err := g.hn.s.endOrphanTunnels(context.Background()); err != nil {
		t.Fatal(err)
	}
	g.ended(id, "FAILED", "server_restarted", "")

	// Removing the computer stops the picture at once.
	id, ws = g.connected()
	g.owner.do("DELETE", "/devices/"+g.device, nil, 204)
	g.closed(ws)
	g.ended(id, "REVOKED", "device_revoked", "")
}

func TestOrphanCleanupLeavesAppSessionsAlone(t *testing.T) {
	w := newWorld(t)
	id := w.request("view")
	if err := w.hn.s.endOrphanTunnels(context.Background()); err != nil {
		t.Fatal(err)
	}
	if state := w.state(id)["state"]; state != "AWAITING_APPROVAL" {
		t.Fatalf("an app session became %v", state)
	}
}

func TestGatewayTunnelBelongsToItsUser(t *testing.T) {
	g := newGatewayWorld(t)
	other, otherID := g.hn.member(g.owner, "tina", "technician")
	g.owner.do("PUT", "/groups/"+g.group+"/members", map[string]any{"items": []any{
		map[string]any{"user_id": otherID, "capabilities": []string{"view", "control"}}}}, 200)
	id := g.ask(g.owner, 201, nil).body["id"].(string)

	status := func(c *client, session string) int {
		t.Helper()
		ws, res, err := g.dial(c, session)
		if err == nil {
			ws.CloseNow() //nolint:errcheck
			t.Fatal("the tunnel opened")
		}
		if res == nil {
			t.Fatalf("no answer: %v", err)
		}
		return res.StatusCode
	}
	if got := status(other, id); got != 404 {
		t.Fatalf("another user's cookie: %d", got)
	}
	if got := status(g.hn.client(), id); got != 401 {
		t.Fatalf("no cookie: %d", got)
	}
	if got := status(g.owner, "019c0000-0000-7000-8000-000000000000"); got != 404 {
		t.Fatalf("no such session: %d", got)
	}
	// None of that used the session up.
	ws := g.tunnel(g.owner, id)
	g.read(ws, "sync")
	// One tunnel for one session.
	if got := status(g.owner, id); got != 409 {
		t.Fatalf("a second tunnel: %d", got)
	}
	if g.guacd.dialed() != 1 {
		t.Fatalf("guacd was dialled %d times", g.guacd.dialed())
	}
}
