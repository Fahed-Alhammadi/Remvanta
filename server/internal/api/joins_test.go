package api

import (
	"encoding/json"
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

type asking struct {
	d      *testDevice
	secret []byte
	id     string
	nonce  []byte
	ip     string
}

func (hn *harness) askBody(d *testDevice, secret []byte, name string) map[string]any {
	return map[string]any{"commitment": secure.Encode(secure.JoinCommitment(d.pub, secret)), "name": name, "platform": "windows", "os_version": "Windows 11",
		"agent_version": "0.11.0", "public_key": secure.Encode(d.pub), "key_protection": "software"}
}

// ask sends the first step from an address.
func (hn *harness) ask(ip, name string) *asking {
	hn.t.Helper()
	a := &asking{d: &testDevice{}, secret: secure.RandomBytes(32), ip: ip}
	a.d.key, a.d.pub = newKey(hn.t)
	c := hn.client()
	c.ip = ip
	res := c.do("POST", "/agent/join", hn.askBody(a.d, a.secret, name), 201)
	a.id = res.body["id"].(string)
	a.nonce, _ = secure.Decode(res.body["nonce"].(string))
	return a
}

func (hn *harness) joinState(a *asking, want int) response {
	hn.t.Helper()
	c := hn.client()
	c.ip = a.ip
	return c.do("POST", "/agent/join/"+a.id, map[string]any{"secret": secure.Encode(a.secret),
		"proof": hn.sign(a.d.key, secure.JoinMessage(uuid.MustParse(a.id), a.nonce, a.secret, a.d.pub))}, want)
}

func (hn *harness) waiting(admin *client) []map[string]any {
	hn.t.Helper()
	var out []map[string]any
	for _, v := range admin.do("GET", "/join-requests", nil, 200).body["items"].([]any) {
		out = append(out, v.(map[string]any))
	}
	return out
}

func TestAComputerAsksAndIsAccepted(t *testing.T) {
	hn := newHarness(t)
	admin, secret, _ := hn.owner()
	a := hn.ask("203.0.113.20", "Office PC")
	if got := hn.waiting(admin); len(got) != 0 {
		t.Fatalf("seen before it showed its secret: %v", got)
	}
	if got := hn.joinState(a, 200).body["state"]; got != "waiting" {
		t.Fatalf("state %v", got)
	}
	list := hn.waiting(admin)
	if len(list) != 1 || list[0]["name"] != "Office PC" || list[0]["ip"] != "203.0.113.20" {
		t.Fatalf("list: %v", list)
	}
	// Both sides work out the same code.
	code := list[0]["code"].(string)
	key, _ := secure.Decode(hn.client().do("GET", "/server/info", nil, 200).body["signing_key"].(string))
	if want := secure.JoinCode(key, a.d.pub, a.secret, a.nonce); code != want {
		t.Fatalf("code %q, the computer shows %q", code, want)
	}
	// Waiting gives nothing: no entry and no token.
	if n := len(admin.do("GET", "/devices", nil, 200).body["items"].([]any)); n != 0 {
		t.Fatalf("%d devices before the answer", n)
	}
	// Accepting needs a fresh proof of who accepts, and the code that was shown.
	hn.advance(11 * time.Minute)
	accept := "/join-requests/" + a.id + "/accept"
	if got := admin.do("POST", accept, map[string]any{"code": code}, 403).code(); got != "STEP_UP_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	hn.stepUp(admin, secret)
	admin.do("POST", accept, map[string]any{"code": "0000 - 0000"}, 404)
	made := admin.do("POST", accept, map[string]any{"code": code}, 201)
	admin.do("POST", accept, map[string]any{"code": code}, 404)
	answer := hn.joinState(a, 200).body
	if answer["state"] != "accepted" || answer["organization"] != "Test Org" {
		t.Fatalf("answer: %v", answer)
	}
	a.d.id = answer["device"].(map[string]any)["id"].(string)
	if a.d.id != made.body["id"] {
		t.Fatal("the computer was told another id")
	}
	// It is an ordinary computer now.
	if hn.deviceToken(a.d) == "" {
		t.Fatal("no token")
	}
	if len(hn.waiting(admin)) != 0 {
		t.Fatal("still waiting")
	}
	raw, _ := json.Marshal(admin.do("GET", "/audit?limit=100", nil, 200).body)
	if !strings.Contains(string(raw), "device.join_accepted") {
		t.Fatal("not in the audit log")
	}
}

func TestAComputerIsRejectedLeavesOrRunsOut(t *testing.T) {
	hn := newHarness(t)
	admin, _, _ := hn.owner()
	a := hn.ask("203.0.113.20", "Office PC")
	hn.joinState(a, 200)
	code := hn.waiting(admin)[0]["code"]
	admin.do("POST", "/join-requests/"+a.id+"/reject", map[string]any{"code": code}, 204)
	if got := hn.joinState(a, 200).body["state"]; got != "rejected" {
		t.Fatalf("state %v", got)
	}
	admin.do("POST", "/join-requests/"+a.id+"/accept", map[string]any{"code": code}, 404)

	b := hn.ask("203.0.113.21", "Left")
	hn.joinState(b, 200)
	hn.client().do("POST", "/agent/join/"+b.id+"/leave", map[string]any{"secret": secure.Encode(secure.RandomBytes(32))}, 204)
	if len(hn.waiting(admin)) != 1 {
		t.Fatal("a stranger took it back")
	}
	hn.client().do("POST", "/agent/join/"+b.id+"/leave", map[string]any{"secret": secure.Encode(b.secret)}, 204)
	if len(hn.waiting(admin)) != 0 {
		t.Fatal("still there after it left")
	}

	c := hn.ask("203.0.113.22", "Slow")
	hn.joinState(c, 200)
	hn.advance(joinTTL + time.Second)
	if len(hn.waiting(admin)) != 0 {
		t.Fatal("still there after its time")
	}
	if got := hn.joinState(c, 404).code(); got != "JOIN_GONE" {
		t.Fatalf("got %s", got)
	}
	if n := len(admin.do("GET", "/devices", nil, 200).body["items"].([]any)); n != 0 {
		t.Fatalf("%d devices", n)
	}
	raw, _ := json.Marshal(admin.do("GET", "/audit?limit=100", nil, 200).body)
	for _, event := range []string{"device.join_rejected", "device.join_expired"} {
		if !strings.Contains(string(raw), event) {
			t.Fatalf("no %s in the audit log", event)
		}
	}
}

func TestAJoinRequestProvesItsKeyAndItsSecret(t *testing.T) {
	hn := newHarness(t)
	admin, _, _ := hn.owner()
	// Another secret than the one it committed to: a stranger who saw the id learns nothing and breaks nothing.
	a := hn.ask("203.0.113.20", "Office PC")
	good := a.secret
	a.secret = secure.RandomBytes(32)
	hn.joinState(a, 404)
	a.secret = good
	hn.joinState(a, 200)
	// A key it does not hold.
	b := hn.ask("203.0.113.21", "Thief")
	b.d.key, _ = newKey(t)
	hn.joinState(b, 404)
	if got := hn.waiting(admin); len(got) != 1 {
		t.Fatalf("list: %v", got)
	}
	// What hides, reorders or overlays text is left out of a name, and one with nothing to read is refused.
	for name, want := range map[string]string{"a\nb": "ab", "PC\u202egnp": "PCgnp", "a\u200bb\u3164": "ab", "Fahed\u2019s \U0001F4BB\ufe0f": "Fahed\u2019s \U0001F4BB",
		"e\u0301\u0301\u0301\u0301": "e\u0301\u0301", strings.Repeat("x", 200): strings.Repeat("x", 128)} {
		if got := plainText(name, 128); got != want {
			t.Fatalf("%q became %q", name, got)
		}
	}
	d := &testDevice{}
	d.key, d.pub = newKey(t)
	for _, name := range []string{"", " ", "\u3164\u2800", "\u202e", "..."} {
		hn.client().do("POST", "/agent/join", hn.askBody(d, a.secret, name), 400)
	}
}

func TestAnAcceptedComputerThatLeavesIsNoDeadEntry(t *testing.T) {
	hn := newHarness(t)
	admin, _, _ := hn.owner()
	accept := func(a *asking) {
		hn.joinState(a, 200)
		admin.do("POST", "/join-requests/"+a.id+"/accept", map[string]any{"code": hn.waiting(admin)[0]["code"]}, 201)
	}
	leave := func(a *asking) {
		hn.client().do("POST", "/agent/join/"+a.id+"/leave", map[string]any{"secret": secure.Encode(a.secret)}, 204)
	}
	devices := func() int { return len(admin.do("GET", "/devices", nil, 200).body["items"].([]any)) }
	a := hn.ask("203.0.113.20", "Left at once")
	accept(a)
	leave(a)
	if devices() != 0 {
		t.Fatal("an entry stayed for a computer that left")
	}
	// One that is in use cannot be removed that way.
	b := hn.ask("203.0.113.20", "In use")
	accept(b)
	b.d.id = hn.joinState(b, 200).body["device"].(map[string]any)["id"].(string)
	c := hn.client()
	c.bearer = hn.deviceToken(b.d)
	c.do("POST", "/agent/heartbeat", heartbeat, 200)
	leave(b)
	if devices() != 1 {
		t.Fatal("a computer in use was removed")
	}
}

func (hn *harness) full(ip string) {
	hn.t.Helper()
	d := &testDevice{}
	d.key, d.pub = newKey(hn.t)
	c := hn.client()
	c.ip = ip
	if got := c.do("POST", "/agent/join", hn.askBody(d, secure.RandomBytes(32), "One more"), 429).code(); got != "JOIN_FULL" {
		hn.t.Fatalf("got %s", got)
	}
}

func TestAFloodOfRequestsKeepsNobodyOut(t *testing.T) {
	hn := newHarness(t)
	admin, _, _ := hn.owner()
	limits := joinLimitsFor(false)
	first := hn.ask("203.0.113.20", "Real")
	hn.joinState(first, 200)
	// One address, and one home's worth of IPv6 addresses.
	for i := range limits.perAddress {
		hn.joinState(hn.ask(fmt.Sprintf("[2001:db8:1:2::%d]", i+1), fmt.Sprint("Flood ", i)), 200)
	}
	hn.full("[2001:db8:1:2::ffff]")
	for i := limits.perAddress + 1; i < limits.waiting; i++ {
		hn.joinState(hn.ask(fmt.Sprintf("198.51.100.%d", 100+i), fmt.Sprint("Flood ", i)), 200)
	}
	hn.full("192.0.2.1")
	if got := hn.waiting(admin); len(got) != limits.waiting || got[0]["name"] != "Real" {
		t.Fatalf("%d waiting, first %v", len(got), got[0]["name"])
	}
	// The person opens the window for adding: now their own computer gets in.
	admin.do("GET", "/join-requests?adding=true", nil, 200)
	hn.joinState(hn.ask("192.0.2.1", "Mine"), 200)
	hn.advance(joinWindow + time.Second)
	hn.full("192.0.2.2")
	// Answered ones give their place back.
	for _, r := range hn.waiting(admin)[1:] {
		admin.do("POST", "/join-requests/"+r["id"].(string)+"/reject", map[string]any{"code": r["code"]}, 204)
	}
	hn.ask("192.0.2.2", "Next")
}

func TestTheOwnersOwnNetworkHasRoomOfItsOwn(t *testing.T) {
	hn := newHarness(t)
	admin, _, _ := hn.owner() // at 198.51.100.7
	admin.do("GET", "/join-requests?adding=true", nil, 200)
	for i := 0; i < joinLimitsFor(true).silent; i++ {
		hn.ask(fmt.Sprintf("192.0.2.%d", i%200+1), "Flood")
	}
	hn.full("203.0.113.5")
	hn.joinState(hn.ask("198.51.100.7", "At home"), 200)
	hn.advance(joinWindow + time.Second)
	hn.full("198.51.100.7")
}

// askThroughProxy is ask with the header that a proxy adds, or anybody who wants to look like one.
func (hn *harness) askThroughProxy(ip, name string, want int) *asking {
	hn.t.Helper()
	a := &asking{d: &testDevice{}, secret: secure.RandomBytes(32), ip: ip}
	a.d.key, a.d.pub = newKey(hn.t)
	c := hn.client()
	c.ip, c.header = ip, map[string]string{"X-Forwarded-For": "203.0.113.5"}
	res := c.do("POST", "/agent/join", hn.askBody(a.d, a.secret, name), want)
	if want != 201 {
		if res.code() != "JOIN_FULL" {
			hn.t.Fatalf("got %s", res.code())
		}
		return nil
	}
	a.id = res.body["id"].(string)
	a.nonce, _ = secure.Decode(res.body["nonce"].(string))
	return a
}

// Anybody can add the header, from any number of addresses: together they get half of the
// places, waiting or not yet, and half of the tries.
func TestRequestsThroughAProxyLeaveHalfOfThePlaces(t *testing.T) {
	for _, open := range []bool{false, true} {
		hn := newHarness(t)
		admin, _, _ := hn.owner()
		if open {
			admin.do("GET", "/join-requests?adding=true", nil, 200)
		}
		half := joinLimitsFor(open).waiting / 2
		var silent []*asking
		for i := range half {
			silent = append(silent, hn.askThroughProxy(fmt.Sprintf("192.0.2.%d", i%3+1), "Flood", 201))
		}
		hn.askThroughProxy("192.0.2.9", "Flood", 429)
		for _, a := range silent {
			hn.joinState(a, 200)
		}
		hn.askThroughProxy("192.0.2.9", "Flood", 429)
		for i := range half {
			hn.joinState(hn.ask(fmt.Sprintf("203.0.113.%d", i+1), "Direct"), 200)
		}
		if got := len(hn.waiting(admin)); got != 2*half {
			t.Fatalf("window open %v: %d waiting", open, got)
		}
	}
	hn := newHarness(t)
	for range joinLimitsFor(false).asks / 2 {
		a := hn.askThroughProxy("192.0.2.1", "Comes and goes", 201)
		hn.joinState(a, 200)
		hn.client().do("POST", "/agent/join/"+a.id+"/leave", map[string]any{"secret": secure.Encode(a.secret)}, 204)
	}
	hn.askThroughProxy("192.0.2.1", "Comes and goes", 429)
	hn.ask("203.0.113.1", "Direct")
	hn.advance(joinTTL + time.Second)
	hn.askThroughProxy("192.0.2.1", "Later", 201)
}

func TestAProxyThatIsNotTrustedIsNotOneComputer(t *testing.T) {
	hn := newHarness(t)
	admin, _, _ := hn.owner()
	admin.do("GET", "/join-requests?adding=true", nil, 200)
	for i := range joinLimitsFor(true).perAddress + 2 {
		hn.joinState(hn.askThroughProxy("172.18.0.1", fmt.Sprint("PC ", i), 201), 200)
	}
	if got := hn.waiting(admin); got[0]["through_proxy"] != true {
		t.Fatalf("the person is not told that the address is a proxy's: %v", got[0])
	}
}

func TestGuessingAtTheCodeIsBounded(t *testing.T) {
	hn := newHarness(t)
	// Leaving before the secret was shown frees nothing.
	for range joinLimitsFor(false).perAddress {
		a := hn.ask("203.0.113.1", "Silent")
		hn.client().do("POST", "/agent/join/"+a.id+"/leave", map[string]any{"secret": secure.Encode(a.secret)}, 204)
	}
	hn.full("203.0.113.1")
	// They go after a minute, but one address gets only so many tries, and all together too.
	tries := joinLimitsFor(false).perAddress
	for tries < joinsPerAddress {
		hn.advance(joinRevealTTL + time.Second)
		for range joinLimitsFor(false).perAddress {
			hn.ask("203.0.113.1", "Silent")
			tries++
		}
	}
	hn.advance(joinRevealTTL + time.Second)
	hn.full("203.0.113.1")
	for i := tries; i < joinLimitsFor(false).asks; i++ {
		if i%10 == 0 {
			hn.advance(joinRevealTTL + time.Second)
		}
		hn.ask(fmt.Sprintf("198.51.100.%d", i), "Silent")
	}
	hn.advance(joinRevealTTL + time.Second)
	hn.full("192.0.2.77")
	hn.advance(joinTTL)
	hn.ask("192.0.2.77", "Later")
}

func TestJoinRequestsCanBeTurnedOff(t *testing.T) {
	hn := newHarness(t)
	admin, _, _ := hn.owner()
	member, _ := hn.member(admin, "tess", "technician")
	member.do("GET", "/join-requests", nil, 403)
	open := hn.ask("203.0.113.9", "Waits")
	hn.joinState(open, 200)
	silent := hn.ask("203.0.113.9", "Silent")
	admin.header = map[string]string{"If-Match": "1"}
	admin.do("PUT", "/settings/devices", map[string]any{"allow_requests": false}, 200)
	d := &testDevice{}
	d.key, d.pub = newKey(t)
	if got := hn.client().do("POST", "/agent/join", hn.askBody(d, secure.RandomBytes(32), "PC"), 403).code(); got != "JOIN_OFF" {
		t.Fatalf("got %s", got)
	}
	hn.joinState(open, 404)
	hn.joinState(silent, 404)
	if admin.do("GET", "/join-requests", nil, 200).body["allowed"] != false {
		t.Fatal("the console is not told that it is off")
	}
}
