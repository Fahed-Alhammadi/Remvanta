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
	"net/http/httptest"
	"strconv"
	"strings"
	"testing"
	"testing/fstest"
	"time"

	"github.com/coder/websocket"
	"github.com/google/uuid"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// signalSchemas names the contract schema for the payload of each message the server sends.
var signalSchemas = map[string]string{
	"hello": "SignalHello", "session.requested": "SignalSessionRequested", "session.authorized": "SignalSessionAuthorized",
	"session.state": "SignalSessionState", "session.ended": "SignalSessionEnded", "session.revoked": "SignalSessionEnded",
	"lease.renewed": "SignalLeaseRenewed", "relay.credentials": "SignalRelayCredentials", "error": "SignalError",
	"rtc.hello": "SignalRtcHello", "rtc.offer": "SignalRtcDescription", "rtc.answer": "SignalRtcDescription", "rtc.ice": "SignalRtcIce",
	"tunnel.offer": "SignalTunnelKey", "tunnel.answer": "SignalTunnelKey",
}

type signalMessage struct {
	Type         string         `json:"type"`
	SessionID    string         `json:"session_id"`
	EventVersion int64          `json:"event_version"`
	InReplyTo    string         `json:"in_reply_to"`
	Payload      map[string]any `json:"payload"`
}

// endpoint is one enrolled app with its signaling connection.
type endpoint struct {
	hn    *harness
	dev   *testDevice
	token string
	// Connects the way a browser page has to.
	browser bool
	// The computer this window of a browser is for.
	window string
	ws     *websocket.Conn
	inbox  chan signalMessage
	closed chan struct{}
}

func (hn *harness) wsServer() *httptest.Server {
	hn.t.Helper()
	srv := httptest.NewServer(hn.h)
	hn.t.Cleanup(srv.Close)
	return srv
}

// connect opens the device's signaling connection and checks every message that arrives
// against the contract.
func (hn *harness) connect(srv *httptest.Server, d *testDevice) *endpoint {
	hn.t.Helper()
	e := &endpoint{hn: hn, dev: d, token: hn.deviceToken(d), inbox: make(chan signalMessage, 256), closed: make(chan struct{})}
	e.dial(srv)
	if hello := e.expect("hello"); hello.Payload["device_id"] != d.id {
		hn.t.Fatalf("hello names %v", hello.Payload["device_id"])
	}
	return e
}

func (e *endpoint) dial(srv *httptest.Server) {
	t := e.hn.t
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	options := &websocket.DialOptions{HTTPHeader: http.Header{"Authorization": {"Bearer " + e.token}}}
	if e.browser {
		// A browser cannot set a header: the token travels as a subprotocol, with the Origin a page sends.
		options = &websocket.DialOptions{Subprotocols: []string{"remvanta.v1", "bearer." + e.token}, HTTPHeader: http.Header{"Origin": {srv.URL}}}
	}
	address := "ws" + strings.TrimPrefix(srv.URL, "http") + "/ws/v1"
	if e.window != "" {
		address += "?window=" + e.window
	}
	ws, _, err := websocket.Dial(ctx, address, options)
	if err != nil {
		t.Fatalf("signaling connection: %v", err)
	}
	if e.browser && ws.Subprotocol() != "remvanta.v1" {
		t.Fatalf("the server chose the subprotocol %q", ws.Subprotocol())
	}
	e.ws = ws
	closed := make(chan struct{})
	e.closed = closed
	t.Cleanup(func() { ws.CloseNow() }) //nolint:errcheck
	go func() {
		defer close(closed)
		for {
			_, data, err := ws.Read(context.Background())
			if err != nil {
				return
			}
			var raw any
			var m signalMessage
			if json.Unmarshal(data, &raw) != nil || json.Unmarshal(data, &m) != nil {
				t.Errorf("signaling: not JSON: %s", data)
				return
			}
			if err := contract.Components.Schemas["SignalEnvelope"].Value.VisitJSON(raw); err != nil {
				t.Errorf("signaling: envelope of %s does not match the contract: %v\n%s", m.Type, err, data)
			}
			name, known := signalSchemas[m.Type]
			if !known {
				t.Errorf("signaling: message type %q is not in the contract", m.Type)
			} else if err := contract.Components.Schemas[name].Value.VisitJSON(raw.(map[string]any)["payload"]); err != nil {
				t.Errorf("signaling: %s does not match %s: %v\n%s", m.Type, name, err, data)
			}
			e.inbox <- m
		}
	}()
}

// expect returns the next message of the given type, skipping session.state updates.
func (e *endpoint) expect(typ string) signalMessage {
	e.hn.t.Helper()
	deadline := time.After(5 * time.Second)
	for {
		select {
		case m := <-e.inbox:
			if m.Type == typ {
				return m
			}
			if m.Type != "session.state" {
				e.hn.t.Fatalf("signaling: expected %s, got %s %v", typ, m.Type, m.Payload)
			}
		case <-deadline:
			e.hn.t.Fatalf("signaling: no %s arrived", typ)
		}
	}
}

// expectState waits for a session.state with the given state.
func (e *endpoint) expectState(state string) signalMessage {
	e.hn.t.Helper()
	for {
		if m := e.expect("session.state"); m.Payload["state"] == state {
			return m
		}
	}
}

// quiet fails if anything but a state update is waiting.
func (e *endpoint) quiet() {
	e.hn.t.Helper()
	time.Sleep(100 * time.Millisecond)
	for {
		select {
		case m := <-e.inbox:
			if m.Type != "session.state" {
				e.hn.t.Fatalf("signaling: unexpected %s %v", m.Type, m.Payload)
			}
		default:
			return
		}
	}
}

func (e *endpoint) send(typ, session string, payload any) string {
	e.hn.t.Helper()
	id := uuid.NewString()
	raw, _ := json.Marshal(map[string]any{"v": 1, "type": typ, "session_id": session, "message_id": id, "payload": payload})
	if err := e.ws.Write(context.Background(), websocket.MessageText, raw); err != nil {
		e.hn.t.Fatalf("signaling: send %s: %v", typ, err)
	}
	return id
}

// refused sends a message and expects the server to answer it with the given error code.
func (e *endpoint) refused(code, typ, session string, payload any) {
	e.hn.t.Helper()
	id := e.send(typ, session, payload)
	m := e.expect("error")
	if m.Payload["code"] != code || m.InReplyTo != id {
		e.hn.t.Fatalf("signaling: %s was answered with %v (in reply to %s), expected %s", typ, m.Payload, m.InReplyTo, code)
	}
}

// world is a server with a host, a controller app and a technician who may use the host.
type world struct {
	hn         *harness
	srv        *httptest.Server
	owner      *client
	tech       *client
	techID     string
	group      string
	policy     string
	host, ctrl *endpoint
	secret     string // the owner's two-step secret
}

var allCaps = []string{"view", "control", "clipboard", "files", "audio", "restart"}

func newWorld(t *testing.T) *world {
	hn := newHarness(t)
	w := &world{hn: hn, srv: hn.wsServer()}
	w.owner, w.secret, _ = hn.owner()
	body := policyBody("Support")
	body["allowed_capabilities"] = []string{"view", "control", "clipboard"}
	w.policy = w.owner.do("POST", "/policies", body, 201).body["id"].(string)
	w.group = w.owner.do("POST", "/groups", map[string]any{"name": "Office", "policy_id": w.policy}, 201).body["id"].(string)
	w.tech, w.techID = hn.member(w.owner, "tech", "technician")
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{
		map[string]any{"user_id": w.techID, "capabilities": []string{"view", "control", "clipboard", "files"}}}}, 200)
	w.host = hn.connect(w.srv, hn.enroll(w.owner, w.group))
	w.ctrl = hn.connect(w.srv, hn.enroll(w.owner, hn.defaultGroup(w.owner)))
	w.beat(w.host, []string{"view", "control", "files"})
	w.tech.bearer = w.ctrl.token
	return w
}

func (w *world) beat(e *endpoint, caps []string) {
	hb := map[string]any{}
	for k, v := range heartbeat {
		hb[k] = v
	}
	hb["capabilities"] = caps
	c := w.hn.client()
	c.bearer = e.token
	c.do("POST", "/agent/heartbeat", hb, 200)
}

// request asks for a session as the technician and returns its id once the host has it.
func (w *world) request(caps ...string) string {
	w.hn.t.Helper()
	res := w.tech.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": caps}, 201)
	if res.body["state"] != "AWAITING_APPROVAL" {
		w.hn.t.Fatalf("new session is %v", res.body["state"])
	}
	id := res.body["id"].(string)
	if m := w.host.expect("session.requested"); m.SessionID != id {
		w.hn.t.Fatalf("host was asked about %s", m.SessionID)
	}
	return id
}

// authorized takes a session to AUTHORIZED and returns both grants.
func (w *world) authorized(caps ...string) (id string, hostGrant, ctrlGrant signalMessage) {
	w.hn.t.Helper()
	id = w.request(caps...)
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": caps})
	return id, w.host.expect("session.authorized"), w.ctrl.expect("session.authorized")
}

// connected takes a session all the way to CONNECTED.
func (w *world) connected() string {
	w.hn.t.Helper()
	id, _, _ := w.authorized("view")
	w.ctrl.send("rtc.hello", id, map[string]any{"nonce": secure.Encode(secure.RandomBytes(32))})
	w.host.expect("rtc.hello")
	w.host.send("rtc.state", id, map[string]any{"state": "connected", "route": "direct"})
	w.ctrl.send("rtc.state", id, map[string]any{"state": "connected", "route": "direct"})
	w.host.expectState("CONNECTED")
	w.ctrl.expectState("CONNECTED")
	return id
}

func (w *world) state(id string) map[string]any {
	return w.owner.do("GET", "/sessions/"+id, nil, 200).body
}

func (w *world) sweep() {
	w.hn.t.Helper()
	if err := w.hn.s.sweep(context.Background()); err != nil {
		w.hn.t.Fatal(err)
	}
}

func (w *world) ended(id, state, reason string) {
	w.hn.t.Helper()
	typ := "session.ended"
	if state == "REVOKED" {
		typ = "session.revoked"
	}
	for _, e := range []*endpoint{w.host, w.ctrl} {
		select {
		case <-e.closed: // a revoked device is disconnected and may not get the message
			continue
		default:
		}
		if m := e.expect(typ); m.Payload["state"] != state || m.Payload["reason"] != reason || m.SessionID != id {
			w.hn.t.Fatalf("%s: got %v", typ, m.Payload)
		}
	}
	got := w.state(id)
	if got["state"] != state || got["end_reason"] != reason || got["ended_at"] == nil {
		w.hn.t.Fatalf("session is %v / %v / ended %v, expected %s / %s", got["state"], got["end_reason"], got["ended_at"], state, reason)
	}
}

// ---------------------------------------------------------------- tests

func TestStateMachine(t *testing.T) {
	for from, tos := range transitions {
		for _, to := range tos {
			if _, ok := transitions[to]; !ok {
				t.Errorf("%s leads to unknown state %s", from, to)
			}
			if to == "REQUESTED" || to == from {
				t.Errorf("%s must not lead to %s", from, to)
			}
		}
	}
	for _, state := range []string{"ENDED", "DECLINED", "EXPIRED", "FAILED", "REVOKED"} {
		if !terminal(state) {
			t.Errorf("%s must be final", state)
		}
	}
	// Nothing may jump from waiting for approval to connected.
	for _, state := range []string{"REQUESTED", "AWAITING_APPROVAL"} {
		for _, to := range transitions[state] {
			if to == "NEGOTIATING" || to == "CONNECTED" || to == "RECONNECTING" || to == "ENDED" {
				t.Errorf("%s can reach %s without a grant", state, to)
			}
		}
	}
	if schema := contract.Components.Schemas["SessionState"].Value.Enum; len(schema) != len(transitions) {
		t.Errorf("the contract lists %d states, the server %d", len(schema), len(transitions))
	}
}

func TestSessionFromRequestToEnd(t *testing.T) {
	w := newWorld(t)
	// Asked for view, control, clipboard and files. Files: the policy does not allow it.
	// Clipboard: the host does not support it. So the host is offered view and control.
	res := w.tech.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control", "clipboard", "files"}}, 201)
	id := res.body["id"].(string)
	asked := w.host.expect("session.requested")
	if fmt.Sprint(asked.Payload["requested_capabilities"]) != "[view control]" || asked.Payload["user"].(map[string]any)["name"] != "tech" {
		t.Fatalf("the host was shown %v", asked.Payload)
	}
	w.ctrl.quiet()

	// The device is reserved from the request on.
	other, _ := w.hn.member(w.owner, "second", "technician")
	other.bearer = w.ctrl.token
	if got := w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{
		map[string]any{"user_id": w.techID, "capabilities": []string{"view", "control", "clipboard", "files"}},
		map[string]any{"user_id": w.hn.userID(w.owner, "second"), "capabilities": []string{"view"}}}}, 200); got.status != 200 {
		t.Fatal("members")
	}
	if got := other.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view"}}, 409).code(); got != "BUSY" {
		t.Fatalf("a second request got %s", got)
	}

	// The host cannot approve more than it was offered, and only the host can answer.
	w.host.refused("INVALID", "session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view", "clipboard"}})
	w.host.refused("INVALID", "session.decision", id, map[string]any{"approve": true, "capabilities": []string{"control"}})
	w.ctrl.refused("NOT_FOUND", "session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
	w.ctrl.refused("INVALID_STATE", "rtc.hello", id, map[string]any{"nonce": "x"})

	// The person at the host approves view only.
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
	hostGrant, ctrlGrant := w.host.expect("session.authorized"), w.ctrl.expect("session.authorized")
	if hostGrant.Payload["role"] != "host" || ctrlGrant.Payload["role"] != "controller" {
		t.Fatal("roles are wrong")
	}
	if hostGrant.Payload["peer"].(map[string]any)["public_key"] != secure.Encode(w.ctrl.dev.pub) ||
		ctrlGrant.Payload["peer"].(map[string]any)["public_key"] != secure.Encode(w.host.dev.pub) {
		t.Fatal("each side must be given the other's enrolled key")
	}

	// Both grants are the same and carry the server's signature over the signed fields.
	auth := ctrlGrant.Payload["authorization"].(map[string]any)
	if fmt.Sprint(auth) != fmt.Sprint(hostGrant.Payload["authorization"]) || fmt.Sprint(auth["capabilities"]) != "[view]" {
		t.Fatalf("grants differ or are too wide: %v", auth)
	}
	key, _ := secure.Decode(w.hn.client().do("GET", "/server/info", nil, 200).body["signing_key"].(string))
	expiry, _ := time.Parse(time.RFC3339, auth["grant_expires_at"].(string))
	message := secure.AuthorizationMessage(uuid.MustParse(id), uuid.MustParse(w.host.dev.id), uuid.MustParse(w.ctrl.dev.id), []string{"view"},
		uint64(auth["policy_revision"].(float64)), uint64(expiry.Unix()))
	sig, _ := secure.Decode(auth["signature"].(string))
	if !ed25519.Verify(key, message, sig) {
		t.Fatal("the grant's signature does not verify")
	}
	if ed25519.Verify(key, secure.AuthorizationMessage(uuid.MustParse(id), uuid.MustParse(w.host.dev.id), uuid.MustParse(w.ctrl.dev.id), []string{"view", "control"},
		uint64(auth["policy_revision"].(float64)), uint64(expiry.Unix())), sig) {
		t.Fatal("the signature also covers a wider grant")
	}
	if want := w.hn.clock().Add(3600 * time.Second); !expiry.Equal(want) {
		t.Fatalf("grant expires %v, expected %v", expiry, want)
	}

	// Relay credentials are in the form coturn checks, and each end gets its own.
	turn := ctrlGrant.Payload["ice_servers"].([]any)[1].(map[string]any)
	username := turn["username"].(string)
	mac := hmac.New(sha1.New, w.hn.s.turnSecret)
	mac.Write([]byte(username))
	if turn["credential"] != base64.StdEncoding.EncodeToString(mac.Sum(nil)) {
		t.Fatal("the relay password is not the HMAC of the user name")
	}
	until, _ := strconv.ParseInt(strings.SplitN(username, ":", 2)[0], 10, 64)
	if until != w.hn.clock().Add(relayCredentialTTL).Unix() || !strings.Contains(fmt.Sprint(turn["urls"]), "turn:127.0.0.1:3478?transport=udp") {
		t.Fatalf("relay credentials: %v", turn)
	}
	if hostGrant.Payload["ice_servers"].([]any)[1].(map[string]any)["username"] == username {
		t.Fatal("both ends were given the same relay user")
	}

	if st := w.owner.do("GET", "/devices/"+w.host.dev.id, nil, 200).body["status"]; st != "BUSY" {
		t.Fatalf("a device in a session shows %v", st)
	}

	// WebRTC setup passes through unchanged, and only between the two ends.
	nonce := secure.Encode(secure.RandomBytes(32))
	w.ctrl.send("rtc.hello", id, map[string]any{"nonce": nonce})
	if m := w.host.expect("rtc.hello"); m.Payload["nonce"] != nonce {
		t.Fatal("rtc.hello was changed on the way")
	}
	w.ctrl.expectState("NEGOTIATING")
	binding := map[string]any{"v": 1, "device_id": w.host.dev.id, "nonce": nonce, "signature": "c2ln"}
	w.host.send("rtc.offer", id, map[string]any{"sdp": "v=0 offer", "binding": binding})
	if m := w.ctrl.expect("rtc.offer"); m.Payload["sdp"] != "v=0 offer" || m.Payload["binding"].(map[string]any)["signature"] != "c2ln" {
		t.Fatalf("offer arrived as %v", m.Payload)
	}
	w.ctrl.send("rtc.answer", id, map[string]any{"sdp": "v=0 answer", "binding": binding})
	w.host.expect("rtc.answer")
	w.host.send("rtc.ice", id, map[string]any{"candidate": "candidate:1 1 udp 1 192.0.2.1 5000 typ host", "sdp_mid": "0", "sdp_mline_index": 0})
	w.ctrl.expect("rtc.ice")
	w.host.quiet()

	stranger := w.hn.connect(w.srv, w.hn.enroll(w.owner, w.group))
	stranger.refused("NOT_FOUND", "rtc.ice", id, map[string]any{"candidate": "x"})
	stranger.refused("NOT_FOUND", "lease.renew", id, map[string]any{})
	stranger.refused("NOT_FOUND", "session.end", id, map[string]any{})
	stranger.refused("NOT_FOUND", "relay.refresh", id, map[string]any{})
	w.ctrl.quiet()

	// Connected when both ends say so; relayed if either end is.
	w.host.send("rtc.state", id, map[string]any{"state": "connected", "route": "direct"})
	w.host.quiet()
	if w.state(id)["state"] != "NEGOTIATING" {
		t.Fatal("one end alone made the session connected")
	}
	w.ctrl.send("rtc.state", id, map[string]any{"state": "connected", "route": "relay"})
	if m := w.ctrl.expectState("CONNECTED"); m.Payload["route"] != "relay" {
		t.Fatalf("route: %v", m.Payload)
	}
	w.host.expectState("CONNECTED")

	w.ctrl.send("lease.renew", id, map[string]any{})
	w.ctrl.expect("lease.renewed")
	w.ctrl.send("relay.refresh", id, map[string]any{})
	w.ctrl.expect("relay.credentials")
	w.ctrl.refused("INVALID", "rtc.state", id, map[string]any{"state": "connected"})
	w.ctrl.refused("INVALID", "no.such.type", id, map[string]any{})

	// A drop and a recovery.
	w.host.send("rtc.state", id, map[string]any{"state": "reconnecting"})
	w.ctrl.expectState("RECONNECTING")
	w.host.send("rtc.state", id, map[string]any{"state": "connected", "route": "relay"})
	w.ctrl.expectState("CONNECTED")
	w.host.expectState("CONNECTED")

	// Who may see the session.
	if n := len(w.tech.do("GET", "/sessions?active=true", nil, 200).body["items"].([]any)); n != 1 {
		t.Fatalf("the requester sees %d live sessions", n)
	}
	if n := len(other.do("GET", "/sessions", nil, 200).body["items"].([]any)); n != 0 {
		t.Fatalf("another technician sees %d sessions", n)
	}
	other.do("GET", "/sessions/"+id, nil, 404)
	other.do("POST", "/sessions/"+id+"/end", nil, 404)
	if n := len(w.owner.do("GET", "/sessions?state=CONNECTED&route=relay&device_id="+w.host.dev.id+"&user_id="+w.techID, nil, 200).body["items"].([]any)); n != 1 {
		t.Fatalf("filters found %d", n)
	}
	w.owner.do("GET", "/sessions?state=NOPE", nil, 400)

	// Stop on the controller ends it for both, and frees the device.
	w.hn.advance(90 * time.Second)
	w.beat(w.host, []string{"view", "control", "files"})
	w.ctrl.send("session.end", id, map[string]any{})
	w.ended(id, "ENDED", "ended_by_controller")
	w.ctrl.refused("INVALID_STATE", "rtc.ice", id, map[string]any{"candidate": "x"})
	w.ctrl.refused("INVALID_STATE", "lease.renew", id, map[string]any{})
	w.tech.do("POST", "/sessions/"+id+"/end", nil, 200) // ending twice changes nothing
	if st := w.owner.do("GET", "/devices/"+w.host.dev.id, nil, 200).body["status"]; st != "ONLINE" {
		t.Fatalf("after the session the device shows %v", st)
	}
	w.request("view")

	// The audit log tells the story, and holds no session content.
	events := w.owner.do("GET", "/audit?limit=100", nil, 200)
	var story []string
	for _, item := range events.body["items"].([]any) {
		e := item.(map[string]any)
		if e["session_id"] == id {
			story = append([]string{e["event"].(string)}, story...)
			if e["event"] == "session.ended" && (e["metadata"].(map[string]any)["connected_seconds"] != "90" || e["metadata"].(map[string]any)["route"] != "relay") {
				t.Errorf("end event: %v", e["metadata"])
			}
		}
	}
	if fmt.Sprint(story) != "[session.requested session.approved session.connected session.ended]" {
		t.Fatalf("audit story: %v", story)
	}
	for _, secret := range []string{"v=0 offer", "192.0.2.1", nonce, username} {
		if strings.Contains(string(events.raw), secret) {
			t.Fatalf("the audit log contains session setup data: %s", secret)
		}
	}
}

func (hn *harness) userID(admin *client, name string) string {
	for _, item := range admin.do("GET", "/users?limit=100", nil, 200).body["items"].([]any) {
		if u := item.(map[string]any); u["username"] == name {
			return u["id"].(string)
		}
	}
	hn.t.Fatalf("no user %s", name)
	return ""
}

func TestWhoMayAskForASession(t *testing.T) {
	w := newWorld(t)
	ask := func(c *client, caps []string, want int) response {
		t.Helper()
		return c.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": caps}, want)
	}
	// From a browser alone: no enrolled app, no session.
	w.tech.bearer = ""
	if got := ask(w.tech, []string{"view"}, 401).code(); got != "DEVICE_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	w.tech.bearer = w.ctrl.token
	ask(w.tech, []string{"control"}, 400) // view is always part of a request
	ask(w.tech, []string{"view", "fly"}, 400)

	// Not a member of the device's group: the device does not exist for them.
	outsider, _ := w.hn.member(w.owner, "outsider", "technician")
	outsider.bearer = w.ctrl.token
	if got := ask(outsider, []string{"view"}, 404).code(); got != "NOT_FOUND" {
		t.Fatalf("got %s", got)
	}
	// An auditor never connects, even as a member.
	auditor, auditorID := w.hn.member(w.owner, "aud", "auditor")
	auditor.bearer = w.ctrl.token
	viewer, viewerID := w.hn.member(w.owner, "eye", "viewer")
	viewer.bearer = w.ctrl.token
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{
		map[string]any{"user_id": w.techID, "capabilities": []string{"control"}},
		map[string]any{"user_id": auditorID, "capabilities": allCaps},
		map[string]any{"user_id": viewerID, "capabilities": allCaps}}}, 200)
	ask(auditor, []string{"view"}, 403)
	// A member without view here is denied, and the denial is in the audit log.
	if got := ask(w.tech, []string{"view", "control"}, 403).code(); got != "ACCESS_DENIED" {
		t.Fatalf("got %s", got)
	}
	if n := len(w.owner.do("GET", "/audit?event=session.requested&outcome=denied", nil, 200).body["items"].([]any)); n != 1 {
		t.Fatalf("%d denials were logged", n)
	}
	// A viewer is offered view only, whatever they ask for.
	ask(viewer, []string{"view", "control"}, 201)
	if m := w.host.expect("session.requested"); fmt.Sprint(m.Payload["requested_capabilities"]) != "[view]" {
		t.Fatalf("a viewer was offered %v", m.Payload["requested_capabilities"])
	}
	// A device cannot connect to itself, and a host that is not connected is offline.
	w.owner.bearer = w.host.token
	ask(w.owner, []string{"view"}, 400)
	w.owner.bearer = w.ctrl.token
	offline := w.hn.enroll(w.owner, w.group)
	if got := w.owner.do("POST", "/sessions", map[string]any{"device_id": offline.id, "capabilities": []string{"view"}}, 409).code(); got != "OFFLINE" {
		t.Fatalf("got %s", got)
	}
	w.owner.do("POST", "/sessions", map[string]any{"device_id": uuid.NewString(), "capabilities": []string{"view"}}, 404)
}

// An unattended session starts with nobody answering at the host. Every rule has to allow
// it: the policy, the host's own switch, two-step sign-in and a recent proof.
func TestUnattendedSession(t *testing.T) {
	w := newWorld(t)
	w.owner.bearer = w.ctrl.token
	ask := func(c *client, want int) response {
		t.Helper()
		return c.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control"}, "unattended": true}, want)
	}
	hostSwitch := func(on bool) {
		hb := map[string]any{}
		for k, v := range heartbeat {
			hb[k] = v
		}
		hb["unattended_enabled"] = on
		c := w.hn.client()
		c.bearer = w.host.token
		c.do("POST", "/agent/heartbeat", hb, 200)
	}
	policy := func(revision string, allowed bool) {
		w.owner.header = map[string]string{"If-Match": revision}
		body := policyBody("Support")
		body["unattended_allowed"] = allowed
		w.owner.do("PATCH", "/policies/"+w.policy, body, 200)
		w.owner.header = nil
	}

	// The host's switch alone is not enough: an admin has to allow it for the group.
	hostSwitch(true)
	if got := ask(w.owner, 403).code(); got != "UNATTENDED_NOT_ALLOWED" {
		t.Fatalf("got %s", got)
	}
	// The policy alone is not enough either: an admin cannot turn it on for a computer.
	hostSwitch(false)
	policy("1", true)
	if got := ask(w.owner, 403).code(); got != "UNATTENDED_OFF" {
		t.Fatalf("got %s", got)
	}
	hostSwitch(true)
	// Without two-step sign-in: no.
	if got := ask(w.tech, 403).code(); got != "MFA_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	// With an old proof: prove it again first.
	w.hn.advance(11 * time.Minute)
	w.owner.bearer = w.hn.deviceToken(w.ctrl.dev) // device tokens are short-lived
	w.tech.bearer = w.owner.bearer
	if got := ask(w.owner, 403).code(); got != "STEP_UP_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	if n := len(w.owner.do("GET", "/audit?event=session.requested&outcome=denied", nil, 200).body["items"].([]any)); n != 3 {
		t.Fatalf("%d denials were logged, want the three rule denials", n)
	}
	w.host.quiet()

	w.hn.stepUp(w.owner, w.secret)
	res := ask(w.owner, 201)
	id := res.body["id"].(string)
	if res.body["state"] != "AUTHORIZED" || res.body["unattended"] != true || len(res.body["granted_capabilities"].([]any)) != 2 {
		t.Fatalf("unattended session: %v", res.body)
	}
	// The host is told at once, with the grant, and is told that nobody approved it.
	for _, e := range []*endpoint{w.host, w.ctrl} {
		m := e.expect("session.authorized")
		if m.SessionID != id || m.Payload["unattended"] != true {
			t.Fatalf("authorized: %v", m.Payload)
		}
	}
	if n := len(w.owner.do("GET", "/audit?event=session.unattended", nil, 200).body["items"].([]any)); n != 1 {
		t.Fatalf("%d unattended starts were logged", n)
	}
	// It is a session like any other: the host is busy, and the host can end it.
	if got := ask(w.owner, 409).code(); got != "BUSY" {
		t.Fatalf("got %s", got)
	}
	w.host.send("session.end", id, map[string]any{})
	w.ended(id, "ENDED", "ended_by_host")

	// An attended request still asks, and says so.
	res = w.tech.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view"}}, 201)
	if res.body["state"] != "AWAITING_APPROVAL" || res.body["unattended"] != false {
		t.Fatalf("attended session: %v", res.body)
	}
	w.host.expect("session.requested")

	// Turning the policy off ends nothing by itself here (no unattended session is open),
	// and the next unattended request is refused again.
	w.tech.do("POST", "/sessions/"+res.body["id"].(string)+"/end", nil, 200)
	policy("2", false)
	w.hn.stepUp(w.owner, w.secret)
	if got := ask(w.owner, 403).code(); got != "UNATTENDED_NOT_ALLOWED" {
		t.Fatalf("got %s", got)
	}
}

// What a host reports about the clipboard goes to the audit log, without the text, and only
// for a session that was allowed to use it.
func TestActivityIsAudited(t *testing.T) {
	w := newWorld(t)
	w.beat(w.host, []string{"view", "control", "clipboard", "files"})
	connect := func(caps ...string) string {
		id, _, _ := w.authorized(caps...)
		w.ctrl.send("rtc.hello", id, map[string]any{"nonce": secure.Encode(secure.RandomBytes(32))})
		w.host.expect("rtc.hello")
		w.host.send("rtc.state", id, map[string]any{"state": "connected", "route": "direct"})
		w.ctrl.send("rtc.state", id, map[string]any{"state": "connected", "route": "direct"})
		w.host.expectState("CONNECTED")
		w.ctrl.expectState("CONNECTED")
		return id
	}
	id := connect("view", "clipboard")
	w.host.send("session.activity", id, map[string]any{"kind": "clipboard_to_host", "bytes": 12})
	w.host.send("session.activity", id, map[string]any{"kind": "clipboard_from_host", "bytes": 3})
	// Only the host reports, and only things that exist.
	w.ctrl.refused("NOT_FOUND", "session.activity", id, map[string]any{"kind": "clipboard_to_host", "bytes": 1})
	w.host.refused("INVALID", "session.activity", id, map[string]any{"kind": "screenshot", "bytes": 1})
	w.host.refused("INVALID", "session.activity", id, map[string]any{"kind": "clipboard_to_host", "bytes": -1})
	items := w.owner.do("GET", "/audit?event=session.clipboard", nil, 200).body["items"].([]any)
	if len(items) != 2 {
		t.Fatalf("%d clipboard uses were logged, want 2", len(items))
	}
	first := items[1].(map[string]any)
	meta := first["metadata"].(map[string]any)
	if meta["direction"] != "to_host" || meta["bytes"] != "12" || first["actor_name"] != "tech" || first["session_id"] != id {
		t.Fatalf("audit line: %v", first)
	}
	// The clipboard was granted, files were not.
	w.host.refused("NOT_GRANTED", "session.activity", id, map[string]any{"kind": "file_to_host", "bytes": 1})
	w.host.send("session.end", id, map[string]any{})
	w.ended(id, "ENDED", "ended_by_host")
	// A report that was on its way when the session ended still counts, for a short while.
	w.host.send("session.activity", id, map[string]any{"kind": "clipboard_to_host", "bytes": 3})
	logged := func() int {
		return len(w.owner.do("GET", "/audit?event=session.clipboard", nil, 200).body["items"].([]any))
	}
	for i := 0; logged() != 3; i++ {
		if i > 200 {
			t.Fatalf("%d clipboard uses were logged after the late report, want 3", logged())
		}
		time.Sleep(10 * time.Millisecond)
	}
	w.hn.advance(31 * time.Second)
	w.host.refused("INVALID_STATE", "session.activity", id, map[string]any{"kind": "clipboard_to_host", "bytes": 1})

	// The owner adds files to the policy.
	w.owner.header = map[string]string{"If-Match": "1"}
	body := policyBody("Support")
	body["allowed_capabilities"] = []string{"view", "control", "clipboard", "files"}
	w.owner.do("PATCH", "/policies/"+w.policy, body, 200)
	w.owner.header = nil
	id = connect("view", "files")
	w.host.send("session.activity", id, map[string]any{"kind": "file_to_host", "bytes": 4096})
	w.host.send("session.activity", id, map[string]any{"kind": "file_from_host", "bytes": 7})
	// Many small files at once come as a sum that says how many they are.
	w.host.send("session.activity", id, map[string]any{"kind": "file_to_host", "bytes": 3400000, "files": 12})
	for _, wrong := range []any{0, -1, 1.5, "12"} {
		w.host.refused("INVALID", "session.activity", id, map[string]any{"kind": "file_to_host", "bytes": 1, "files": wrong})
	}
	w.host.send("session.end", id, map[string]any{})
	w.ended(id, "ENDED", "ended_by_host")
	items = w.owner.do("GET", "/audit?event=session.file", nil, 200).body["items"].([]any)
	if len(items) != 3 {
		t.Fatalf("file transfers in the audit log: %v", items)
	}
	sum := items[0].(map[string]any)["metadata"].(map[string]any)
	single := items[2].(map[string]any)["metadata"].(map[string]any)
	if _, counted := single["files"]; counted || single["bytes"] != "4096" || sum["files"] != "12" || sum["bytes"] != "3400000" {
		t.Fatalf("one file: %v, twelve files: %v", single, sum)
	}

	// A session that was not allowed the clipboard cannot be reported as using it.
	id = connect("view")
	w.host.refused("NOT_GRANTED", "session.activity", id, map[string]any{"kind": "clipboard_to_host", "bytes": 1})
	w.host.send("session.end", id, map[string]any{})
	w.ended(id, "ENDED", "ended_by_host")

	// The devices reach each other a moment before the server has heard it from both: a
	// report that arrives in that moment is recorded too.
	id, _, _ = w.authorized("view", "clipboard")
	w.ctrl.send("rtc.hello", id, map[string]any{"nonce": secure.Encode(secure.RandomBytes(32))})
	w.host.expect("rtc.hello")
	w.host.send("rtc.state", id, map[string]any{"state": "connected", "route": "direct"})
	w.host.send("session.activity", id, map[string]any{"kind": "clipboard_to_host", "bytes": 5})
	for i := 0; logged() != 4; i++ {
		if i > 200 {
			t.Fatalf("%d clipboard uses were logged after the early report, want 4", logged())
		}
		time.Sleep(10 * time.Millisecond)
	}
}

// A browser is a device of its own kind: it belongs to one person and is in nobody's list.
func TestBrowserViewer(t *testing.T) {
	w := newWorld(t)
	hn := w.hn
	key, pub := newKey(t)
	body := map[string]any{"name": "Chrome on a laptop", "public_key": secure.Encode(pub)}
	id := w.owner.do("POST", "/viewer/devices", body, 201).body["id"].(string)
	if got := w.owner.do("POST", "/viewer/devices", body, 409).code(); got != "KEY_ALREADY_ENROLLED" {
		t.Fatalf("got %s", got)
	}
	// It is in the person's own list and in nobody's device list.
	if items := w.owner.do("GET", "/viewer/devices", nil, 200).body["items"].([]any); len(items) != 1 || items[0].(map[string]any)["id"] != id {
		t.Fatalf("own viewers: %v", items)
	}
	if items := w.tech.do("GET", "/viewer/devices", nil, 200).body["items"].([]any); len(items) != 0 {
		t.Fatalf("another person sees %v", items)
	}
	for _, item := range w.owner.do("GET", "/devices", nil, 200).body["items"].([]any) {
		if item.(map[string]any)["id"] == id {
			t.Fatal("a browser viewer is listed as a device")
		}
	}
	w.owner.do("GET", "/devices/"+id, nil, 404)

	// It proves its key like an app and connects with the token as a subprotocol.
	browser := &endpoint{hn: hn, dev: &testDevice{id: id, key: key, pub: pub}, browser: true, inbox: make(chan signalMessage, 256), closed: make(chan struct{})}
	browser.token = hn.deviceToken(browser.dev)
	browser.dial(w.srv)
	browser.expect("hello")
	asDevice := hn.client()
	asDevice.bearer = browser.token
	asDevice.do("POST", "/agent/heartbeat", heartbeat, 403)

	w.owner.bearer = browser.token
	ask := func(c *client, status int, caps []string, unattended bool) response {
		return c.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": caps, "unattended": unattended}, status)
	}
	// Another person cannot use this browser's registration.
	w.tech.bearer = browser.token
	if got := ask(w.tech, 401, []string{"view"}, false).code(); got != "DEVICE_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	w.tech.bearer = w.ctrl.token

	// Its own person may watch, and the host is told that a browser is asking.
	sid := ask(w.owner, 201, []string{"view"}, false).body["id"].(string)
	asked := w.host.expect("session.requested")
	if controller := asked.Payload["controller"].(map[string]any); controller["platform"] != "browser" || controller["name"] != "Chrome on a laptop" {
		t.Fatalf("the host was shown %v", controller)
	}
	w.host.send("session.decision", sid, map[string]any{"approve": true, "capabilities": []string{"view"}})
	if peer := w.host.expect("session.authorized").Payload["peer"].(map[string]any); peer["platform"] != "browser" {
		t.Fatalf("the host's grant names the peer as %v", peer)
	}
	browser.expect("session.authorized")
	if got := w.owner.do("GET", "/sessions/"+sid, nil, 200).body["controller_platform"]; got != "browser" {
		t.Fatalf("controller_platform is %v", got)
	}

	// Removing the browser ends its session and its access.
	w.owner.do("DELETE", "/viewer/devices/"+id, nil, 204)
	if m := w.host.expect("session.revoked"); m.SessionID != sid || m.Payload["reason"] != "device_revoked" {
		t.Fatalf("the host got %v", m.Payload)
	}
	w.owner.do("DELETE", "/viewer/devices/"+id, nil, 404)
	if got := ask(w.owner, 401, []string{"view"}, false).code(); got != "DEVICE_REQUIRED" {
		t.Fatalf("got %s", got)
	}
}

func TestDeclineAndCancel(t *testing.T) {
	w := newWorld(t)
	id := w.request("view")
	w.host.send("session.decision", id, map[string]any{"approve": false})
	w.ended(id, "DECLINED", "declined_by_host")
	w.host.refused("INVALID_STATE", "session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})

	// The requester changes their mind before the host answers.
	id = w.request("view")
	w.tech.do("POST", "/sessions/"+id+"/end", nil, 200)
	w.ended(id, "FAILED", "cancelled")
	w.ctrl.quiet()
}

func TestSessionTimers(t *testing.T) {
	w := newWorld(t)
	renew := func(id string) {
		t.Helper()
		for _, e := range []*endpoint{w.host, w.ctrl} {
			e.send("lease.renew", id, map[string]any{})
			e.expect("lease.renewed")
		}
	}

	// Nobody answers within the policy's approval time.
	id := w.request("view")
	w.hn.advance(59 * time.Second)
	w.sweep()
	if w.state(id)["state"] != "AWAITING_APPROVAL" {
		t.Fatal("expired early")
	}
	w.hn.advance(time.Second)
	w.sweep()
	w.ended(id, "EXPIRED", "approval_timeout")

	// Approved, but the two ends never start talking.
	id, _, _ = w.authorized("view")
	w.hn.advance(negotiationTimeout)
	w.sweep()
	w.ended(id, "EXPIRED", "negotiation_timeout")

	// They start, but never connect.
	id, _, _ = w.authorized("view")
	w.hn.advance(negotiationTimeout - time.Second)
	w.ctrl.send("rtc.hello", id, map[string]any{"nonce": "bm9uY2U"})
	w.host.expect("rtc.hello")
	renew(id)
	w.hn.advance(negotiationTimeout - time.Second)
	w.sweep()
	if w.state(id)["state"] != "NEGOTIATING" {
		t.Fatal("negotiation ended early")
	}
	w.hn.advance(time.Second)
	w.sweep()
	w.ended(id, "FAILED", "negotiation_timeout")

	// One end stops renewing its lease: the session fails closed for both.
	id = w.connected()
	w.hn.advance(leaseDuration - time.Second)
	w.host.send("lease.renew", id, map[string]any{})
	w.host.expect("lease.renewed")
	w.hn.advance(time.Second)
	w.sweep()
	w.ended(id, "FAILED", "lease_expired")

	// The connection drops and does not come back.
	id = w.connected()
	w.ctrl.send("rtc.state", id, map[string]any{"state": "reconnecting"})
	w.host.expectState("RECONNECTING")
	w.hn.advance(reconnectTimeout - 5*time.Second)
	renew(id)
	w.hn.advance(5 * time.Second)
	w.sweep()
	w.ended(id, "FAILED", "reconnect_timeout")

	// The longest a session may last (one hour in this policy), with both leases kept alive.
	id = w.connected()
	for range 3600/20 - 1 {
		w.hn.advance(20 * time.Second)
		renew(id)
		w.sweep()
	}
	if w.state(id)["state"] != "CONNECTED" {
		t.Fatalf("ended before its time: %v", w.state(id))
	}
	w.hn.advance(20 * time.Second)
	w.sweep()
	w.ended(id, "ENDED", "max_duration")
}

func TestRevocationEndsSessionsAtOnce(t *testing.T) {
	w := newWorld(t)

	// An admin ends it.
	id := w.connected()
	w.owner.do("POST", "/sessions/"+id+"/end", nil, 200)
	w.ended(id, "REVOKED", "ended_by_admin")

	// The policy it was granted under changes.
	id = w.connected()
	w.owner.header = map[string]string{"If-Match": "1"}
	body := policyBody("Support")
	body["allowed_capabilities"] = []string{"view", "control", "clipboard"}
	w.owner.do("PATCH", "/policies/"+w.policy, body, 200)
	w.owner.header = nil
	w.ended(id, "REVOKED", "policy_changed")

	// The requester is narrowed in the group, then removed from it.
	id = w.connected()
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{map[string]any{"user_id": w.techID, "capabilities": []string{"view", "control"}}}}, 200)
	w.host.quiet() // still covers what the session was offered
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{}}, 200)
	w.ended(id, "REVOKED", "membership_changed")
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{map[string]any{"user_id": w.techID, "capabilities": []string{"view"}}}}, 200)

	// The requester's account is disabled.
	id = w.connected()
	w.owner.do("PATCH", "/users/"+w.techID, map[string]any{"status": "disabled"}, 200)
	w.ended(id, "REVOKED", "user_changed")
	w.owner.do("PATCH", "/users/"+w.techID, map[string]any{"status": "active"}, 200)
	w.tech.do("POST", "/auth/login", map[string]any{"identifier": "tech", "password": "tech-password-123"}, 200)

	// The host is revoked: the session ends and the host is disconnected.
	id = w.connected()
	w.owner.do("DELETE", "/devices/"+w.host.dev.id, nil, 204)
	select {
	case <-w.host.closed:
	case <-time.After(5 * time.Second):
		t.Fatal("a revoked device stayed connected")
	}
	if m := w.ctrl.expect("session.revoked"); m.Payload["reason"] != "device_revoked" {
		t.Fatalf("got %v", m.Payload)
	}
	if got := w.state(id); got["state"] != "REVOKED" {
		t.Fatalf("session is %v", got["state"])
	}
}

func TestReconnectingToSignalingCatchesUp(t *testing.T) {
	w := newWorld(t)
	id := w.request("view")
	w.host.ws.CloseNow() //nolint:errcheck
	<-w.host.closed
	w.host.dial(w.srv)
	w.host.expect("hello")
	if m := w.host.expect("session.requested"); m.SessionID != id {
		t.Fatal("the waiting request was not sent again")
	}
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
	w.host.expect("session.authorized")
	w.ctrl.expect("session.authorized")

	w.ctrl.ws.CloseNow() //nolint:errcheck
	<-w.ctrl.closed
	w.ctrl.dial(w.srv)
	w.ctrl.expect("hello")
	if m := w.ctrl.expect("session.authorized"); m.SessionID != id || m.Payload["role"] != "controller" {
		t.Fatal("the grant was not sent again")
	}

	// A second connection for the same device replaces the first.
	first := w.ctrl.closed
	w.ctrl.dial(w.srv)
	select {
	case <-first:
	case <-time.After(5 * time.Second):
		t.Fatal("the old connection stayed open")
	}
}

func TestSignalingNeedsADeviceToken(t *testing.T) {
	hn := newHarness(t)
	srv := hn.wsServer()
	for _, header := range []http.Header{{}, {"Authorization": {"Bearer nope"}}} {
		_, res, err := websocket.Dial(context.Background(), "ws"+strings.TrimPrefix(srv.URL, "http")+"/ws/v1", &websocket.DialOptions{HTTPHeader: header})
		if err == nil || res == nil || res.StatusCode != 401 {
			t.Fatalf("signaling without a valid token: %v %v", res, err)
		}
	}
	// A web page on another site cannot open the socket even with a token.
	owner, _, _ := hn.owner()
	d := hn.enroll(owner, hn.defaultGroup(owner))
	_, res, err := websocket.Dial(context.Background(), "ws"+strings.TrimPrefix(srv.URL, "http")+"/ws/v1",
		&websocket.DialOptions{HTTPHeader: http.Header{"Authorization": {"Bearer " + hn.deviceToken(d)}, "Origin": {"https://evil.example"}}})
	if err == nil || res.StatusCode != 403 {
		t.Fatalf("a cross-site page opened signaling: %v", err)
	}
	// An oversized message ends the connection.
	e := hn.connect(srv, d)
	e.ws.Write(context.Background(), websocket.MessageText, []byte(`{"v":1,"type":"rtc.ice","payload":{"candidate":"`+strings.Repeat("a", signalMaxBytes)+`"}}`)) //nolint:errcheck
	select {
	case <-e.closed:
	case <-time.After(5 * time.Second):
		t.Fatal("an oversized message was accepted")
	}
}

func TestOverviewAndStatusFilter(t *testing.T) {
	w := newWorld(t)
	w.hn.s.relayUp = func(context.Context) bool { return true }
	w.beat(w.ctrl, []string{"view"})
	offline := w.hn.enroll(w.owner, w.group) // enrolled, never seen
	denied := w.hn.connect(w.srv, w.hn.enroll(w.owner, w.group))
	c := w.hn.client()
	c.bearer = denied.token
	c.do("POST", "/agent/heartbeat", map[string]any{"agent_version": "0.1.0", "capabilities": []string{"view"}, "unattended_enabled": false,
		"readiness": map[string]any{"screen": "denied", "control": "unknown", "audio": "unknown"}}, 200)
	id := w.connected()

	o := w.owner.do("GET", "/overview", nil, 200).body
	if fmt.Sprint(o["devices"]) != "map[busy:1 needs_permission:1 offline:1 online:1]" {
		t.Fatalf("devices: %v", o["devices"])
	}
	if fmt.Sprint(o["sessions"]) != "map[active:1 direct:1 relay:0 server:0 waiting:0]" || fmt.Sprint(o["health"]) != "map[database:ok relay:ok]" {
		t.Fatalf("overview: %v", o)
	}
	// The filter and the status each device reports are worked out in two places. They must agree.
	want := map[string]string{"ONLINE": w.ctrl.dev.id, "BUSY": w.host.dev.id, "OFFLINE": offline.id, "NEEDS_PERMISSION": denied.dev.id}
	for status, device := range want {
		items := w.owner.do("GET", "/devices?status="+status, nil, 200).body["items"].([]any)
		if len(items) != 1 || items[0].(map[string]any)["id"] != device || items[0].(map[string]any)["status"] != status {
			t.Fatalf("filter %s gave %v", status, items)
		}
	}
	w.owner.do("GET", "/devices?status=nope", nil, 400)

	// A technician counts only the devices of their groups and their own sessions, and gets no health.
	o = w.tech.do("GET", "/overview", nil, 200).body
	if fmt.Sprint(o["devices"]) != "map[busy:1 needs_permission:1 offline:1 online:0]" || o["health"] != nil {
		t.Fatalf("technician overview: %v", o)
	}
	other, _ := w.hn.member(w.owner, "nobody", "viewer")
	o = other.do("GET", "/overview", nil, 200).body
	if fmt.Sprint(o["devices"]) != "map[busy:0 needs_permission:0 offline:0 online:0]" || fmt.Sprint(o["sessions"]) != "map[active:0 direct:0 relay:0 server:0 waiting:0]" {
		t.Fatalf("a user with no group sees %v", o)
	}
	auditor, _ := w.hn.member(w.owner, "books", "auditor")
	if o = auditor.do("GET", "/overview", nil, 200).body; fmt.Sprint(o["devices"]) != "map[busy:1 needs_permission:1 offline:1 online:1]" || o["health"] != nil {
		t.Fatalf("auditor overview: %v", o)
	}

	// Everything goes offline when heartbeats stop; the session's host too.
	w.owner.do("POST", "/sessions/"+id+"/end", nil, 200)
	w.hn.advance(offlineAfter + time.Second)
	if o = w.owner.do("GET", "/overview", nil, 200).body; fmt.Sprint(o["devices"]) != "map[busy:0 needs_permission:0 offline:4 online:0]" {
		t.Fatalf("after silence: %v", o["devices"])
	}
}

func TestConsoleFiles(t *testing.T) {
	hn := newHarness(t)
	hn.s.console = fstest.MapFS{
		"index.html":        {Data: []byte("<!doctype html><title>console</title>")},
		"assets/app-abc.js": {Data: []byte("console.log(1)")},
		"favicon.svg":       {Data: []byte("<svg/>")},
	}
	get := func(method, path string) *httptest.ResponseRecorder {
		rec := httptest.NewRecorder()
		hn.h.ServeHTTP(rec, httptest.NewRequest(method, path, nil))
		return rec
	}
	// The console does its own routing, so any page address gets index.html, never cached.
	for _, p := range []string{"/", "/devices", "/devices/0190-abc", "/sign-in"} {
		rec := get("GET", p)
		if rec.Code != 200 || !strings.Contains(rec.Body.String(), "<title>console</title>") || rec.Header().Get("Cache-Control") != "no-store" ||
			!strings.HasPrefix(rec.Header().Get("Content-Type"), "text/html") || !strings.Contains(rec.Header().Get("Content-Security-Policy"), "default-src 'self'") ||
			rec.Header().Get("X-Frame-Options") != "DENY" {
			t.Fatalf("%s: %d %v", p, rec.Code, rec.Header())
		}
	}
	rec := get("GET", "/assets/app-abc.js")
	if rec.Code != 200 || rec.Header().Get("Content-Type") != "text/javascript; charset=utf-8" || !strings.Contains(rec.Header().Get("Cache-Control"), "immutable") ||
		rec.Header().Get("X-Content-Type-Options") != "nosniff" {
		t.Fatalf("asset: %d %v", rec.Code, rec.Header())
	}
	if rec = get("GET", "/favicon.svg"); rec.Header().Get("Content-Type") != "image/svg+xml" {
		t.Fatalf("favicon: %v", rec.Header())
	}
	// A missing file is a 404, not the page; the API keeps its own JSON errors.
	for _, p := range []string{"/assets/gone.js", "/missing.png", "/etc/passwd.txt"} {
		if rec = get("GET", p); rec.Code != 404 {
			t.Fatalf("%s: %d", p, rec.Code)
		}
	}
	// A path that tries to climb out is cleaned by the router before it reaches the files.
	if rec = get("GET", "/../../etc/passwd.txt"); rec.Code != 307 || rec.Header().Get("Location") != "/etc/passwd.txt" {
		t.Fatalf("climbing path: %d %v", rec.Code, rec.Header())
	}
	if rec = get("GET", "/api/v1/nope"); rec.Code != 404 || !strings.Contains(rec.Body.String(), `"code":"NOT_FOUND"`) {
		t.Fatalf("api 404: %d %s", rec.Code, rec.Body)
	}
	if rec = get("POST", "/devices"); rec.Code != 405 {
		t.Fatalf("POST to a page: %d", rec.Code)
	}
	if rec = get("HEAD", "/"); rec.Code != 200 || rec.Body.Len() != 0 {
		t.Fatalf("HEAD: %d %d", rec.Code, rec.Body.Len())
	}
	// A server built without the console says so.
	hn.s.console = fstest.MapFS{}
	if rec = get("GET", "/"); rec.Code != 200 || !strings.Contains(rec.Body.String(), "not part of this build") {
		t.Fatalf("without the console: %d %s", rec.Code, rec.Body)
	}
}

func TestRelayURLs(t *testing.T) {
	plain := relayURLs("relay.example.com", false)
	if len(plain) != 2 || strings.Contains(fmt.Sprint(plain), "turns:") {
		t.Fatalf("without a certificate: %v", plain)
	}
	withTLS := relayURLs("relay.example.com", true)
	if len(withTLS) != 3 || withTLS[2] != "turns:relay.example.com:5349?transport=tcp" {
		t.Fatalf("with a certificate: %v", withTLS)
	}
}

// A policy can keep the clipboard out of sessions that nobody at the host answered, and
// only out of those.
func TestUnattendedClipboardSwitch(t *testing.T) {
	w := newWorld(t)
	w.owner.bearer = w.ctrl.token
	hb := map[string]any{}
	for k, v := range heartbeat {
		hb[k] = v
	}
	hb["capabilities"], hb["unattended_enabled"] = []string{"view", "control", "clipboard"}, true
	c := w.hn.client()
	c.bearer = w.host.token
	c.do("POST", "/agent/heartbeat", hb, 200)
	policy := func(revision string, clipboard any) map[string]any {
		w.owner.header = map[string]string{"If-Match": revision}
		body := policyBody("Support")
		body["allowed_capabilities"], body["unattended_allowed"] = []string{"clipboard", "control", "view"}, true
		if clipboard != nil {
			body["unattended_clipboard_allowed"] = clipboard
		}
		res := w.owner.do("PATCH", "/policies/"+w.policy, body, 200)
		w.owner.header = nil
		return res.body
	}
	unattended := func() []any {
		t.Helper()
		w.hn.stepUp(w.owner, w.secret)
		res := w.owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "clipboard"}, "unattended": true}, 201)
		id := res.body["id"].(string)
		w.host.expect("session.authorized")
		w.ctrl.expect("session.authorized")
		w.host.send("session.end", id, map[string]any{})
		w.ended(id, "ENDED", "ended_by_host")
		return res.body["granted_capabilities"].([]any)
	}

	// A client that does not know the setting leaves it as it is: allowed.
	if got := policy("1", nil); got["unattended_clipboard_allowed"] != true {
		t.Fatalf("policy: %v", got)
	}
	if got := unattended(); len(got) != 2 {
		t.Fatalf("with the switch on, granted %v", got)
	}
	if got := policy("2", false); got["unattended_clipboard_allowed"] != false {
		t.Fatalf("policy: %v", got)
	}
	if got := unattended(); len(got) != 1 || got[0] != "view" {
		t.Fatalf("with the switch off, granted %v", got)
	}
	// Leaving it out again does not turn it back on.
	if got := policy("3", nil); got["unattended_clipboard_allowed"] != false {
		t.Fatalf("policy: %v", got)
	}
	// A session a person approves can still be offered the clipboard.
	res := w.tech.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "clipboard"}}, 201)
	m := w.host.expect("session.requested")
	if !strings.Contains(fmt.Sprint(m.Payload), "clipboard") {
		t.Fatalf("an attended request lost the clipboard: %v (%v)", m.Payload, res.body)
	}
}

// Nobody connects to an entry that is an app only: the PC it runs on is reached through
// the service, which is another device.
func TestNoSessionToAnAppOnlyDevice(t *testing.T) {
	w := newWorld(t)
	if _, err := w.hn.s.db.Exec(context.Background(), `UPDATE devices SET app_only=true WHERE id=$1`, w.host.dev.id); err != nil {
		t.Fatal(err)
	}
	res := w.tech.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view"}}, 403)
	if res.code() != "DEVICE_APP_ONLY" {
		t.Fatalf("got %s", res.code())
	}
}

// Behind a reverse proxy that puts its own name in the Host header, a browser page's
// signaling connection still comes from the address people use, and only from there.
func TestSignalingFromTheBrowserBehindAProxyThatRewritesTheHost(t *testing.T) {
	w := newWorld(t)
	// Written with the port every https address has anyway, which a browser leaves out.
	w.hn.s.cfg.PublicURL = "https://remote.example:443"
	dial := func(origin string) (*websocket.Conn, *http.Response, error) {
		return websocket.Dial(context.Background(), "ws"+strings.TrimPrefix(w.srv.URL, "http")+"/ws/v1", &websocket.DialOptions{
			Subprotocols: []string{"remvanta.v1", "bearer." + w.ctrl.token}, HTTPHeader: http.Header{"Origin": {origin}}})
	}
	ws, _, err := dial("https://remote.example")
	if err != nil {
		t.Fatalf("a page at the public address was refused: %v", err)
	}
	ws.CloseNow() //nolint:errcheck
	if _, res, err := dial("https://elsewhere.example"); err == nil || res == nil || res.StatusCode != http.StatusForbidden {
		t.Fatalf("a page from another site was let in: %v %v", res, err)
	}
}

// Behind a reverse proxy that puts its own name in the Host header, the relay is still
// named by the address people use: the address behind the proxy means nothing to a device.
func TestTheRelayIsNamedByThePublicAddressBehindAProxy(t *testing.T) {
	hn := newHarness(t)
	hn.s.cfg.PublicURL = "https://remote.example:8443"
	w := &world{hn: hn, srv: hn.wsServer()}
	w.owner, w.secret, _ = hn.owner()
	w.host = hn.connect(w.srv, hn.enroll(w.owner, hn.defaultGroup(w.owner)))
	if got := hn.s.hub.relayHost(uuid.MustParse(w.host.dev.id), uuid.MustParse(w.host.dev.id)); got != "remote.example" {
		t.Fatalf("the relay is named %q", got)
	}
}

// away closes a device's signaling connection the way an app does when it signs in again,
// and waits until the server has noticed.
func (w *world) away(e *endpoint) {
	w.hn.t.Helper()
	e.ws.Close(websocket.StatusNormalClosure, "") //nolint:errcheck
	<-e.closed
	id := uuid.MustParse(e.dev.id)
	for i := 0; w.hn.s.hub.connected(id); i++ {
		if i > 500 {
			w.hn.t.Fatal("the server still thinks the device is connected")
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func TestSetupMessagesWaitForADeviceThatSignsInAgain(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	w.away(w.host)
	w.ctrl.send("rtc.hello", id, map[string]any{"nonce": secure.Encode(secure.RandomBytes(32))})
	for i := range 3 {
		w.ctrl.send("rtc.ice", id, map[string]any{"candidate": fmt.Sprintf("candidate:%d", i), "sdp_mid": "0", "sdp_mline_index": 0})
	}
	w.ctrl.expectState("NEGOTIATING")
	w.ctrl.quiet()
	w.host.dial(w.srv)
	w.host.expect("hello")
	// The grant first: without it the setup messages mean nothing.
	w.host.expect("session.authorized")
	if m := w.host.expect("rtc.hello"); m.SessionID != id {
		t.Fatalf("a message of another session: %v", m)
	}
	for i := range 3 {
		if m := w.host.expect("rtc.ice"); m.Payload["candidate"] != fmt.Sprintf("candidate:%d", i) {
			t.Fatalf("out of order: %v", m.Payload)
		}
	}
	// Once only.
	w.away(w.host)
	w.host.dial(w.srv)
	w.host.expect("hello")
	w.host.expect("session.authorized")
	w.host.quiet()
}

func TestTheEndOfASessionWaitsForADeviceThatSignsInAgain(t *testing.T) {
	w := newWorld(t)
	id := w.connected()
	w.away(w.host)
	w.ctrl.send("session.end", id, map[string]any{})
	w.ctrl.expect("session.ended")
	w.host.dial(w.srv)
	w.host.expect("hello")
	if m := w.host.expect("session.ended"); m.SessionID != id {
		t.Fatalf("got the end of %s", m.SessionID)
	}
}

func TestADeviceThatWasRemovedKeepsNoMessages(t *testing.T) {
	w := newWorld(t)
	id, _, _ := w.authorized("view")
	w.away(w.host)
	w.ctrl.send("rtc.hello", id, map[string]any{"nonce": secure.Encode(secure.RandomBytes(32))})
	w.ctrl.expectState("NEGOTIATING")
	w.hn.s.hub.drop(uuid.MustParse(w.host.dev.id))
	if n := w.hn.s.hub.waiting(uuid.MustParse(w.host.dev.id)); n != 0 {
		t.Fatalf("%d messages still wait for it", n)
	}
}

func TestTheHubKeepsAFewMessagesForAShortTime(t *testing.T) {
	h, id := newHub(), uuid.New()
	for range heldMost + 10 {
		h.send(place{device: id}, []byte("x"), true)
	}
	if n := h.waiting(id); n != heldMost {
		t.Fatalf("%d messages wait", n)
	}
	big := uuid.New()
	for range 10 {
		h.send(place{device: big}, make([]byte, signalMaxBytes), true)
	}
	if n := h.waiting(big); n*signalMaxBytes > heldBytes || n == 0 {
		t.Fatalf("%d large messages wait", n)
	}
	h.send(place{device: uuid.New()}, []byte("x"), false)
	h.tidy(time.Now().Add(heldFor + time.Second))
	if len(h.held) != 0 {
		t.Fatalf("old messages still wait: %d devices", len(h.held))
	}
}

func TestOneMessageTooLargeToHoldDoesNotStopTheServer(t *testing.T) {
	h, id := newHub(), uuid.New()
	h.send(place{device: id}, make([]byte, heldBytes+1), true)
	h.tidy(time.Now())
	if n := h.waiting(id); n != 0 {
		t.Fatalf("%d messages wait", n)
	}
	// Nor does it push out what waits already.
	h.send(place{device: id}, []byte("x"), true)
	h.send(place{device: id}, make([]byte, heldBytes+1), true)
	h.tidy(time.Now())
	if n := h.waiting(id); n != 1 {
		t.Fatalf("%d messages wait", n)
	}
}

// heldTexts is what waits for a device, in order.
func heldTexts(h *hub, device uuid.UUID) string {
	h.mu.Lock()
	defer h.mu.Unlock()
	var texts []string
	for _, m := range h.held[place{device: device}] {
		texts = append(texts, string(m.raw))
	}
	return strings.Join(texts, " ")
}

func hubConn(id uuid.UUID, size int) *signalConn {
	return &signalConn{device: deviceAuth{ID: id}, queue: make(chan queued, size), cancel: func() {}}
}

func TestAMessageForADeviceThatIsTooSlowWaits(t *testing.T) {
	h, id := newHub(), uuid.New()
	slow := hubConn(id, 2)
	h.add(slow)
	h.catchUp(slow)
	for _, text := range []string{"1", "2", "3", "4"} {
		h.send(place{device: id}, []byte(text), true)
	}
	// Room again, but the connection is given up: what comes now must not overtake.
	first := <-slow.queue
	slow.unsent = &first
	h.send(place{device: id}, []byte("5"), true)
	h.remove(slow)
	if got := heldTexts(h, id); got != "1 2 3 4 5" {
		t.Fatalf("waiting: %q", got)
	}
}

func TestWhatAReplacedConnectionDidNotSendGoesFirst(t *testing.T) {
	h, id := newHub(), uuid.New()
	old := hubConn(id, 4)
	h.add(old)
	h.catchUp(old)
	h.send(place{device: id}, []byte("1"), true)
	h.send(place{device: id}, []byte("2"), true)
	h.add(hubConn(id, 4))
	h.send(place{device: id}, []byte("3"), true)
	h.remove(old)
	if got := heldTexts(h, id); got != "1 2 3" {
		t.Fatalf("waiting: %q", got)
	}
}

func TestNothingWaitsForARemovedDeviceWhateverItsConnectionsDo(t *testing.T) {
	h, id := newHub(), uuid.New()
	old, new := hubConn(id, 4), hubConn(id, 1)
	h.add(old)
	h.catchUp(old)
	h.send(place{device: id}, []byte("1"), true)
	h.add(new)
	h.drop(id)
	h.send(place{device: id}, []byte("2"), true)
	h.remove(old)
	h.remove(new)
	if got := heldTexts(h, id); got != "" {
		t.Fatalf("waiting: %q", got)
	}
}

// The PC a browser connects to shows its name on the screen, to a person who cannot check it.
func TestABrowserHasANameThatCanBeRead(t *testing.T) {
	w := newWorld(t)
	register := func(name string, want int) response {
		t.Helper()
		_, pub := newKey(t)
		return w.owner.do("POST", "/viewer/devices", map[string]any{"name": name, "public_key": secure.Encode(pub)}, want)
	}
	for _, name := range []string{"", " \t ", "a\u202eb", "a\u061cb", "a\u2066b", "a\u200bb", "a\x01b", strings.Repeat("W", 65)} {
		register(name, 400)
	}
	if got := register("  Chrome \n on   Linux ", 201).body["name"]; got != "Chrome on Linux" {
		t.Fatalf("the name is %q", got)
	}
	register(strings.Repeat("ü", 64), 201)

	// A browser that was registered with such a name before goes on working.
	old := w.registerBrowser(w.owner, "Chrome on a laptop")
	name := strings.Repeat("W", 100) + "\u202eb\u061c"
	if _, err := w.hn.s.db.Exec(t.Context(), `UPDATE devices SET name=$2 WHERE id=$1`, old.dev.id, name); err != nil {
		t.Fatal(err)
	}
	old.token = w.hn.deviceToken(old.dev)
	w.owner.bearer = old.token
	w.owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view"}}, 201)
	if asked := w.host.expect("session.requested").Payload["controller"].(map[string]any); asked["name"] != name {
		t.Fatalf("the host was shown %v", asked)
	}
	w.owner.do("DELETE", "/viewer/devices/"+old.dev.id, nil, 204)
}
