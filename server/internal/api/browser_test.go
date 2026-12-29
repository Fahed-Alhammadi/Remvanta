package api

import (
	"context"
	"crypto/ed25519"
	"crypto/sha256"
	"fmt"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
	"github.com/coder/websocket"
	"github.com/google/uuid"
)

// browserWorld is a world whose host runs a given version of the app, with a browser
// registered for the owner.
type browserWorld struct {
	*world
	browser *endpoint
}

func (w *world) beatAs(e *endpoint, version string, unattended bool, caps ...string) {
	hb := map[string]any{}
	for k, v := range heartbeat {
		hb[k] = v
	}
	hb["agent_version"], hb["capabilities"], hb["unattended_enabled"] = version, caps, unattended
	c := w.hn.client()
	c.bearer = e.token
	c.do("POST", "/agent/heartbeat", hb, 200)
}

// registerBrowser registers a browser for the person behind c and connects it.
func (w *world) registerBrowser(c *client, name string) *endpoint {
	w.hn.t.Helper()
	key, pub := newKey(w.hn.t)
	id := c.do("POST", "/viewer/devices", map[string]any{"name": name, "public_key": secure.Encode(pub)}, 201).body["id"].(string)
	browser := &endpoint{hn: w.hn, dev: &testDevice{id: id, key: key, pub: pub}, browser: true, inbox: make(chan signalMessage, 256), closed: make(chan struct{})}
	browser.token = w.hn.deviceToken(browser.dev)
	browser.dial(w.srv)
	browser.expect("hello")
	c.bearer = browser.token
	return browser
}

func newBrowserWorld(t *testing.T, hostVersion string) *browserWorld {
	w := newWorld(t)
	w.beatAs(w.host, hostVersion, false, "view", "control", "clipboard", "files")
	return &browserWorld{world: w, browser: w.registerBrowser(w.owner, "Chrome on a laptop")}
}

func (w *world) allowUnattended(revision string) {
	w.owner.header = map[string]string{"If-Match": revision}
	body := policyBody("Support")
	body["allowed_capabilities"], body["unattended_allowed"] = []string{"view", "control", "clipboard"}, true
	w.owner.do("PATCH", "/policies/"+w.policy, body, 200)
	w.owner.header = nil
}

// statement checks the server's signed word in a session.authorized payload and returns
// the role and the time of the second step it vouches for.
func (w *world) statement(m signalMessage) (role string, verified time.Time) {
	w.hn.t.Helper()
	said, ok := m.Payload["user_statement"].(map[string]any)
	if !ok {
		w.hn.t.Fatalf("no user statement in %v", m.Payload)
	}
	role = said["role"].(string)
	var at uint64
	if text, ok := said["verified_at"].(string); ok {
		parsed, err := time.Parse(time.RFC3339, text)
		if err != nil {
			w.hn.t.Fatal(err)
		}
		verified, at = parsed, uint64(parsed.Unix())
	}
	user := uuid.MustParse(m.Payload["user"].(map[string]any)["id"].(string))
	message := secure.UserStatementMessage(uuid.MustParse(m.SessionID), user, role, at)
	signature, _ := secure.Decode(said["signature"].(string))
	if !ed25519.Verify(w.hn.s.signingKey.Public().(ed25519.PublicKey), message, signature) {
		w.hn.t.Fatalf("the user statement does not verify: %v", said)
	}
	return role, verified
}

func TestBrowserControlsAnAppDevice(t *testing.T) {
	w := newBrowserWorld(t, "0.3.0")
	// It asks for everything; it is offered what the policy has, and never files.
	res := w.owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control", "clipboard", "files"}}, 201)
	id := res.body["id"].(string)
	if res.body["state"] != "AWAITING_APPROVAL" {
		t.Fatalf("new session: %v", res.body)
	}
	if asked := w.host.expect("session.requested").Payload["requested_capabilities"]; fmt.Sprint(asked) != "[view control clipboard]" {
		t.Fatalf("the host was asked for %v", asked)
	}
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view", "control", "clipboard"}})
	granted := w.host.expect("session.authorized")
	if got := fmt.Sprint(granted.Payload["authorization"].(map[string]any)["capabilities"]); got != "[view control clipboard]" {
		t.Fatalf("granted %s", got)
	}
	// Both ends are told who asked, signed.
	if role, verified := w.statement(granted); role != "owner" || verified.IsZero() {
		t.Fatalf("statement: %s %v", role, verified)
	}
	w.statement(w.browser.expect("session.authorized"))
	// The device says a browser can control it.
	if got := w.owner.do("GET", "/devices/"+w.host.dev.id, nil, 200).body["control_from_browser"]; got != true {
		t.Fatalf("control_from_browser is %v", got)
	}
}

func TestBrowserWithAnOlderAppOnlyWatches(t *testing.T) {
	w := newBrowserWorld(t, "0.2.0")
	w.allowUnattended("1")
	w.beatAs(w.host, "0.2.0", true, "view", "control", "clipboard")
	if got := w.owner.do("GET", "/devices/"+w.host.dev.id, nil, 200).body["control_from_browser"]; got != false {
		t.Fatalf("control_from_browser is %v", got)
	}
	ask := func(status int, unattended any) response {
		t.Helper()
		body := map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control", "clipboard"}}
		if unattended != nil {
			body["unattended"] = unattended
		}
		return w.owner.do("POST", "/sessions", body, status)
	}
	// That app would refuse a browser alone: it is never sent such a grant.
	if got := ask(409, true).code(); got != "UPDATE_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	// Left to the server, someone there is asked, and only to let the browser watch.
	res := ask(201, nil)
	if res.body["state"] != "AWAITING_APPROVAL" {
		t.Fatalf("session with an older app: %v", res.body)
	}
	if offered := w.host.expect("session.requested").Payload["requested_capabilities"]; fmt.Sprint(offered) != "[view]" {
		t.Fatalf("the older app was asked for %v", offered)
	}
}

// Being in the computer's group is the permission: with the policy and the computer's own
// switch on, a member connects with nobody there, from a browser that computer never met.
func TestGroupMembersConnectUnattended(t *testing.T) {
	w := newBrowserWorld(t, "0.3.0")
	techSecret := w.hn.withTOTP(w.tech)
	browser := w.registerBrowser(w.tech, "Firefox at home")
	ask := func(c *client, status int) response {
		t.Helper()
		return c.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control", "clipboard"}}, status)
	}
	end := func(id string) {
		t.Helper()
		w.host.send("session.end", id, map[string]any{})
		if m := w.host.expect("session.ended"); m.Payload["reason"] != "ended_by_host" {
			t.Fatalf("ended: %v", m.Payload)
		}
		browser.expect("session.ended")
	}
	// The policy does not allow it yet: the person there is asked, as before.
	res := ask(w.tech, 201)
	if res.body["state"] != "AWAITING_APPROVAL" || res.body["unattended"] != false {
		t.Fatalf("without the policy: %v", res.body)
	}
	w.host.expect("session.requested")
	w.tech.do("POST", "/sessions/"+res.body["id"].(string)+"/end", nil, 200)
	w.host.expect("session.ended")
	browser.expect("session.ended")

	w.allowUnattended("1")
	w.beatAs(w.host, "0.3.0", true, "view", "control", "clipboard")
	// A second step that is not recent: prove it again, nothing is started.
	w.hn.advance(20 * time.Minute)
	w.tech.bearer = w.hn.deviceToken(browser.dev)
	if got := ask(w.tech, 403).code(); got != "STEP_UP_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	w.host.quiet()
	w.hn.stepUp(w.tech, techSecret)
	res = ask(w.tech, 201)
	if res.body["state"] != "AUTHORIZED" || res.body["unattended"] != true || fmt.Sprint(res.body["granted_capabilities"]) != "[view control clipboard]" {
		t.Fatalf("a member's session: %v", res.body)
	}
	granted := w.host.expect("session.authorized")
	if granted.Payload["unattended"] != true || granted.Payload["peer"].(map[string]any)["platform"] != "browser" {
		t.Fatalf("the host was told %v", granted.Payload)
	}
	if role, verified := w.statement(granted); role != "technician" || w.hn.clock().Sub(verified) > time.Minute {
		t.Fatalf("statement: %s, proved %v", role, verified)
	}
	browser.expect("session.authorized")
	end(res.body["id"].(string))

	// Someone who is not in the group does not see the computer at all.
	w.hn.stepUp(w.owner, w.secret) // people and members change only with a fresh proof
	other, _ := w.hn.member(w.owner, "guest", "technician")
	w.hn.withTOTP(other)
	w.registerBrowser(other, "Guest's browser")
	ask(other, 404)
	// A member without two-step sign-in is not let in alone: the person there is asked.
	plain, plainID := w.hn.member(w.owner, "plain", "technician")
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{
		map[string]any{"user_id": w.techID, "capabilities": []string{"view", "control", "clipboard"}},
		map[string]any{"user_id": plainID, "capabilities": []string{"view"}}}}, 200)
	w.registerBrowser(plain, "Plain's browser")
	if res := ask(plain, 201); res.body["state"] != "AWAITING_APPROVAL" {
		t.Fatalf("without two-step sign-in: %v", res.body)
	}
}

// When nothing is said, the server picks: nobody is asked when that is allowed. The apps
// get this too.
func TestUnattendedIsChosenWhenItCan(t *testing.T) {
	w := newWorld(t)
	w.owner.bearer = w.ctrl.token
	w.allowUnattended("1")
	ask := func(status int, unattended any) response {
		t.Helper()
		body := map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control"}}
		if unattended != nil {
			body["unattended"] = unattended
		}
		return w.owner.do("POST", "/sessions", body, status)
	}
	stop := func(res response) {
		t.Helper()
		w.owner.do("POST", "/sessions/"+res.body["id"].(string)+"/end", nil, 200)
		w.host.expect("session.ended")
		w.ctrl.expect("session.ended")
	}
	// An app from before 0.3.0 would refuse a controller it has not met: it is asked.
	w.beatAs(w.host, "0.2.0", true, "view", "control")
	res := ask(201, nil)
	if res.body["state"] != "AWAITING_APPROVAL" {
		t.Fatalf("with an older app: %v", res.body)
	}
	w.host.expect("session.requested")
	stop(res)
	// The computer's switch is off: asked.
	w.beatAs(w.host, "0.3.0", false, "view", "control")
	res = ask(201, nil)
	if res.body["state"] != "AWAITING_APPROVAL" {
		t.Fatalf("with the switch off: %v", res.body)
	}
	w.host.expect("session.requested")
	stop(res)
	// All of it allowed: nobody is asked.
	w.beatAs(w.host, "0.3.0", true, "view", "control")
	w.hn.stepUp(w.owner, w.secret)
	res = ask(201, nil)
	if res.body["state"] != "AUTHORIZED" || res.body["unattended"] != true {
		t.Fatalf("left to the server: %v", res.body)
	}
	w.host.expect("session.authorized")
	w.ctrl.expect("session.authorized")
	stop(res)
	// Asking the person there on purpose still works.
	res = ask(201, false)
	if res.body["state"] != "AWAITING_APPROVAL" || res.body["unattended"] != false {
		t.Fatalf("asked on purpose: %v", res.body)
	}
}

// A browser registers itself with no prompt, and one person keeps the newest five.
func TestViewerRegistersWithoutAPromptAndTheOldestGoes(t *testing.T) {
	w := newWorld(t)
	w.hn.advance(20 * time.Minute) // long after the second step
	var first string
	for i := 0; i < maxViewers+1; i++ {
		_, pub := newKey(t)
		made := w.owner.do("POST", "/viewer/devices", map[string]any{"name": fmt.Sprintf("Browser %d", i), "public_key": secure.Encode(pub)}, 201).body["id"].(string)
		if i == 0 {
			first = made
		}
	}
	items := w.owner.do("GET", "/viewer/devices", nil, 200).body["items"].([]any)
	if len(items) != maxViewers || items[0].(map[string]any)["id"] == first {
		t.Fatalf("%d browsers kept, the oldest still there: %v", len(items), items[0].(map[string]any)["id"] == first)
	}
	if n := len(w.owner.do("GET", "/audit?event=viewer.registered", nil, 200).body["items"].([]any)); n != maxViewers+1 {
		t.Fatalf("%d registrations were logged", n)
	}
}

func TestVersionAtLeast(t *testing.T) {
	for have, want := range map[string]bool{"0.3.0": true, "0.3.1": true, "0.10.0": true, "1.0.0": true, "0.2.9": false, "0.2.0": false,
		"": false, "dev": false, "0.3": false, "0.3.0-agent": true, "0.2.0-agent": false, "v0.3.0": false, "0.3.x": false, "-0.3.0": false} {
		if versionAtLeast(have, "0.3.0") != want {
			t.Errorf("%q at least 0.3.0: want %v", have, want)
		}
	}
}

// A desktop app whose sign-in is older than the proof an unattended session needs is not
// turned away when it just asks to connect: the person at the computer is asked, as
// before 0.3.0. Asking for unattended by name still says to sign in again.
func TestAnAppWithAnOldSignInFallsBackToAsking(t *testing.T) {
	w := newWorld(t)
	w.allowUnattended("1")
	verifier := strings.Repeat("v", 50)
	sum := sha256.Sum256([]byte(verifier))
	w.hn.stepUp(w.owner, w.secret)
	to, err := url.Parse(w.owner.do("POST", "/apps/authorize", map[string]any{"client_id": "remvanta-desktop", "redirect_uri": "http://127.0.0.1:53124/callback",
		"code_challenge": b64(sum[:]), "code_challenge_method": "S256", "state": "abc123", "app_name": "Test Mac"}, 200).body["redirect_to"].(string))
	if err != nil {
		t.Fatal(err)
	}
	tokens := w.hn.client().do("POST", "/apps/token", map[string]any{"grant_type": "authorization_code", "client_id": "remvanta-desktop",
		"code": to.Query().Get("code"), "code_verifier": verifier, "redirect_uri": "http://127.0.0.1:53124/callback"}, 200).body
	app := w.hn.client()
	app.bearer = w.ctrl.token
	app.header = map[string]string{accessHeader: tokens["access_token"].(string)}
	ask := func(status int, unattended any) response {
		t.Helper()
		body := map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control"}}
		if unattended != nil {
			body["unattended"] = unattended
		}
		return app.do("POST", "/sessions", body, status)
	}

	// With a fresh sign-in nobody is asked.
	w.beatAs(w.host, "0.3.0", true, "view", "control")
	res := ask(201, nil)
	if res.body["state"] != "AUTHORIZED" || res.body["unattended"] != true {
		t.Fatalf("with a fresh sign-in: %v", res.body)
	}
	w.host.expect("session.authorized")
	w.ctrl.expect("session.authorized")
	app.do("POST", "/sessions/"+res.body["id"].(string)+"/end", nil, 200)
	w.host.expect("session.ended")
	w.ctrl.expect("session.ended")

	// The app was signed in eight days ago. (The clock stays: moving it would sign the
	// devices and the owner out as well.)
	if _, err := w.hn.s.db.Exec(context.Background(), `UPDATE app_tokens SET family_created_at = family_created_at - $1::interval`,
		(unattendedProofMaxAge + 24*time.Hour).String()); err != nil {
		t.Fatal(err)
	}
	w.beatAs(w.host, "0.3.0", true, "view", "control")
	res = ask(201, nil)
	if res.body["state"] != "AWAITING_APPROVAL" || res.body["unattended"] != false {
		t.Fatalf("with an old sign-in: %v", res.body)
	}
	w.host.expect("session.requested")
	app.do("POST", "/sessions/"+res.body["id"].(string)+"/end", nil, 200)
	w.host.expect("session.ended")
	w.ctrl.expect("session.ended")
	if res := ask(403, true); res.code() != "STEP_UP_REQUIRED" {
		t.Fatalf("unattended by name with an old sign-in: %v", res.body)
	}
}

func TestLookingAtTheDiskNeedsFilesAndAFreshProof(t *testing.T) {
	w := newBrowserWorld(t, "0.11.0")
	w.beatAs(w.host, "0.11.0", false, "view", "control", "files", "browse")
	allow := func(revision string, names ...string) {
		t.Helper()
		body := policyBody("Support")
		body["allowed_capabilities"] = names
		w.owner.header = map[string]string{"If-Match": revision}
		w.owner.do("PATCH", "/policies/"+w.policy, body, 200)
		w.owner.header = nil
	}
	ask := func(want int, names ...string) response {
		t.Helper()
		return w.owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": names}, want)
	}
	// Without the right to pass files there is nothing to look for, and a file put anywhere is as much as control.
	allow("1", "view", "files", "browse")
	ask(201, "view", "control", "files", "browse")
	if got := fmt.Sprint(w.host.expect("session.requested").Payload["requested_capabilities"]); got != "[view files]" {
		t.Fatalf("offered %s", got)
	}
	allow("2", "view", "control", "files", "browse") // this also ends that session
	w.hn.advance(11 * time.Minute)
	w.owner.bearer = w.hn.deviceToken(w.browser.dev)
	if got := ask(403, "view", "control", "files", "browse").code(); got != "STEP_UP_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	ask(201, "view", "files")
}

// openWindow connects the same browser once more, for one computer.
func (w *browserWorld) openWindow(computer string) *endpoint {
	w.hn.t.Helper()
	e := &endpoint{hn: w.hn, dev: w.browser.dev, token: w.browser.token, browser: true, window: computer, inbox: make(chan signalMessage, 256), closed: make(chan struct{})}
	e.dial(w.srv)
	e.expect("hello")
	return e
}

func TestABrowserControlsSeveralComputersInWindowsOfTheirOwn(t *testing.T) {
	w := newBrowserWorld(t, "0.12.0")
	second := w.hn.connect(w.srv, w.hn.enroll(w.owner, w.group))
	w.beatAs(second, "0.12.0", false, "view", "control")
	hosts := []*endpoint{w.host, second}
	windows := []*endpoint{w.openWindow(w.host.dev.id), w.openWindow(second.dev.id)}
	var ids []string
	for i, host := range hosts {
		id := w.owner.do("POST", "/sessions", map[string]any{"device_id": host.dev.id, "capabilities": []string{"view"}}, 201).body["id"].(string)
		host.expect("session.requested")
		host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
		host.expect("session.authorized")
		if m := windows[i].expect("session.authorized"); m.SessionID != id {
			t.Fatalf("window %d heard of %s", i, m.SessionID)
		}
		ids = append(ids, id)
	}
	quiet := func(e *endpoint) {
		t.Helper()
		time.Sleep(100 * time.Millisecond)
		for len(e.inbox) > 0 {
			if m := <-e.inbox; m.SessionID != "" && m.SessionID != ids[1] {
				t.Fatalf("the second window heard %s of the first", m.Type)
			}
		}
	}
	quiet(windows[1])
	// The first one is away for a moment: what it must not miss waits for it, and only for it.
	windows[0].ws.CloseNow() //nolint:errcheck
	<-windows[0].closed
	browser := uuid.MustParse(w.browser.dev.id)
	for i := 0; ; i++ {
		w.hn.s.hub.mu.Lock()
		gone := w.hn.s.hub.conns[place{browser, w.host.dev.id}] == nil
		w.hn.s.hub.mu.Unlock()
		if gone {
			break
		} else if i > 100 {
			t.Fatal("the server did not notice")
		}
		time.Sleep(20 * time.Millisecond)
	}
	w.owner.do("POST", "/sessions/"+ids[0]+"/end", nil, 200)
	quiet(windows[1])
	back := w.openWindow(w.host.dev.id)
	if m := back.expect("session.ended"); m.SessionID != ids[0] {
		t.Fatalf("it was told of %s", m.SessionID)
	}
	// The other computer is still controlled, and removing the browser ends that in every window.
	if state := w.state(ids[1])["state"]; state == "ENDED" {
		t.Fatalf("the second session is %v", state)
	}
	w.owner.do("DELETE", "/viewer/devices/"+w.browser.dev.id, nil, 204)
	for _, e := range []*endpoint{w.browser, windows[1], back} {
		select {
		case <-e.closed:
		case <-time.After(5 * time.Second):
			t.Fatal("a window of a removed browser stays connected")
		}
	}
	if n := w.hn.s.hub.waiting(browser); n != 0 {
		t.Fatalf("%d messages wait for a removed browser", n)
	}
}

// ask starts a session with the host as the owner, where a person must accept it.
func (w *browserWorld) ask() string {
	w.hn.t.Helper()
	id := w.owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view"}}, 201).body["id"].(string)
	if m := w.host.expect("session.requested"); m.SessionID != id {
		w.hn.t.Fatalf("the host was asked about %s", m.SessionID)
	}
	return id
}

func (w *browserWorld) accept(id string, page *endpoint) {
	w.hn.t.Helper()
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
	w.host.expect("session.authorized")
	page.expect("session.authorized")
	page.send("rtc.hello", id, map[string]any{"nonce": secure.Encode(secure.RandomBytes(32))})
	w.host.expect("rtc.hello")
	for _, e := range []*endpoint{w.host, page} {
		e.send("rtc.state", id, map[string]any{"state": "connected", "route": "direct"})
	}
	page.expectState("CONNECTED")
}

// later moves the time, and the computer renews its lease as it always does.
func (w *browserWorld) later(id string, d time.Duration) {
	w.hn.t.Helper()
	w.host.send("lease.renew", id, map[string]any{})
	w.host.expect("lease.renewed")
	w.hn.advance(d)
}

// goAway closes a page's connection as a browser does when the page goes away, and as Caddy does when its
// configuration is read again. It returns when the server has heard it.
func (e *endpoint) goAway() {
	e.hn.t.Helper()
	e.ws.Close(websocket.StatusGoingAway, "") //nolint:errcheck
	<-e.closed
	at := place{uuid.MustParse(e.dev.id), e.window}
	for range 500 {
		e.hn.s.hub.mu.Lock()
		gone := e.hn.s.hub.conns[at] == nil
		e.hn.s.hub.mu.Unlock()
		if gone {
			return
		}
		time.Sleep(10 * time.Millisecond)
	}
	e.hn.t.Fatal("the server did not hear that the page went away")
}

func (w *browserWorld) isNow(id, state string) {
	w.hn.t.Helper()
	w.sweep()
	if got := w.state(id); got["state"] != state {
		w.hn.t.Fatalf("the session is %v (%v, %v), expected %s", got["state"], got["end_reason"], got["end_detail"], state)
	}
}

func TestAPageThatIsClosedEndsItsSession(t *testing.T) {
	w := newBrowserWorld(t, "0.12.0")
	page := w.openWindow(w.host.dev.id)
	id := w.ask()
	w.accept(id, page)

	// A line that breaks says nothing about the page.
	page.ws.CloseNow() //nolint:errcheck
	<-page.closed
	w.later(id, pageBack+time.Second)
	w.isNow(id, "CONNECTED")

	// Nor does a proxy that goes away. On a long way a page needs some seconds to come back.
	page = w.openWindow(w.host.dev.id)
	page.expect("session.authorized")
	page.goAway()
	w.later(id, 6*time.Second)
	w.isNow(id, "CONNECTED")
	page = w.openWindow(w.host.dev.id)
	page.expect("session.authorized")
	page.send("lease.renew", id, map[string]any{})
	page.expect("lease.renewed")
	w.later(id, pageBack+time.Second)
	w.isNow(id, "CONNECTED")

	// The tab is closed, and what the page said was lost.
	page.goAway()
	w.later(id, pageBack-time.Second)
	w.isNow(id, "CONNECTED")
	w.later(id, time.Second)
	w.isNow(id, "ENDED")
	// Was it a proxy after all, the page sees an interruption and connects again.
	for _, e := range []*endpoint{w.host, w.openWindow(w.host.dev.id)} {
		if m := e.expect("session.ended"); m.SessionID != id || m.Payload["reason"] != "ended_by_controller" || m.Payload["detail"] != "connection_lost" {
			t.Fatalf("one end heard %v", m.Payload)
		}
	}
	// The computer is free for the next one.
	w.ask()
}

func TestAPageThatSaysThatItIsClosedEndsItsSessionAtOnce(t *testing.T) {
	w := newBrowserWorld(t, "0.12.0")
	for _, how := range []string{"WebSocket", "POST"} {
		page := w.openWindow(w.host.dev.id)
		id := w.ask()
		w.accept(id, page)
		if how == "POST" {
			page.goAway()
			w.owner.do("POST", "/sessions/"+id+"/end", map[string]any{}, 200)
		} else {
			page.send("session.end", id, map[string]any{})
			page.expect("session.ended")
		}
		if m := w.host.expect("session.ended"); m.SessionID != id || m.Payload["reason"] != "ended_by_controller" || m.Payload["detail"] != nil {
			t.Fatalf("%s: the host heard %v", how, m.Payload)
		}
		if how == "POST" {
			w.openWindow(w.host.dev.id).expect("session.ended")
		}
	}
}

// The page is loaded again and asks once more. The one before it must not take that away.
func TestAPageThatIsLoadedAgainKeepsItsNewRequest(t *testing.T) {
	for _, before := range []string{"waiting", "accepted"} {
		w := newBrowserWorld(t, "0.12.0")
		page := w.openWindow(w.host.dev.id)
		old := w.ask()
		if before == "accepted" {
			w.accept(old, page)
		}
		page.goAway()
		w.owner.do("POST", "/sessions/"+old+"/end", map[string]any{}, 200)
		w.host.expect("session.ended")

		page = w.openWindow(w.host.dev.id)
		page.expect("session.ended")
		id := w.ask()
		w.hn.advance(pageBack + time.Second)
		w.isNow(id, "AWAITING_APPROVAL")
		w.accept(id, page)
		w.later(id, pageBack+time.Second)
		w.isNow(id, "CONNECTED")
	}
}

// Nobody waits any more when the person at the computer accepts: that grant is not a word of the page.
func TestAClosedPageDoesNotGetWhatIsAcceptedAfterwards(t *testing.T) {
	w := newBrowserWorld(t, "0.12.0")
	page := w.openWindow(w.host.dev.id)
	id := w.ask()
	page.goAway()
	w.hn.advance(5 * time.Second)
	w.host.send("session.decision", id, map[string]any{"approve": true, "capabilities": []string{"view"}})
	w.host.expect("session.authorized")
	w.isNow(id, "AUTHORIZED")
	w.hn.advance(5 * time.Second)
	w.isNow(id, "ENDED")
}

func TestABrowserHasRoomForSoManyWindows(t *testing.T) {
	h, id := newHub(), uuid.New()
	var last place
	for range maxWindows {
		last = place{id, uuid.NewString()}
		if !h.room(last) {
			t.Fatal("full too early")
		}
		h.add(&signalConn{device: deviceAuth{ID: id}, window: last.window, queue: make(chan queued, 1), cancel: func() {}})
	}
	if h.room(place{id, uuid.NewString()}) || !h.room(last) || !h.room(place{uuid.New(), "x"}) {
		t.Fatal("the wrong ones are let in")
	}
	h.remove(h.conns[last])
	h.tidy(time.Now().Add(heldFor + time.Second))
	if !h.room(place{id, uuid.NewString()}) {
		t.Fatal("a window that is gone still takes a place")
	}
}
