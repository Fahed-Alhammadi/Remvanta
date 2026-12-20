package api

import (
	"bytes"
	"context"
	"net/netip"
	"strings"
	"testing"
	"time"
)

const rdpPassword = "rdp-secret-pass-481"

func rdpBody(group string) map[string]any {
	return map[string]any{"name": "Front desk PC", "group_id": group, "connection": "rdp", "host": "192.0.2.10",
		"username": "frontdesk-user", "password": rdpPassword}
}

func gatewayOf(t *testing.T, body map[string]any) map[string]any {
	t.Helper()
	g, ok := body["gateway"].(map[string]any)
	if !ok {
		t.Fatalf("no gateway in %v", body)
	}
	return g
}

func TestGatewayComputerIsAddedWithItsSignInSealed(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	group := hn.defaultGroup(owner)

	res := owner.do("POST", "/devices", rdpBody(group), 201)
	id := res.body["id"].(string)
	if res.body["connection"] != "rdp" || res.body["status"] != "GATEWAY" || res.body["platform"] != "other" {
		t.Fatalf("got %v", res.body)
	}
	g := gatewayOf(t, res.body)
	if g["host"] != "192.0.2.10" || g["port"] != float64(3389) || g["credentials"] != "stored" || g["security"] != "any" || g["ignore_certificate"] != true {
		t.Fatalf("gateway: %v", g)
	}
	for _, key := range []string{"public_key", "key_fingerprint", "verification_code", "key_protection"} {
		if _, has := res.body[key]; has {
			t.Fatalf("an RDP computer has no key, but %s is there", key)
		}
	}
	caps := res.body["capabilities"].([]any)
	if len(caps) != 3 || caps[0] != "view" || caps[1] != "control" || caps[2] != "clipboard" {
		t.Fatalf("capabilities: %v", caps)
	}

	// The sign-in is nowhere in what the API gives back: not at creation, not when read,
	// not in the list, not in the audit log.
	answers := [][]byte{res.raw, owner.do("GET", "/devices/"+id, nil, 200).raw, owner.do("GET", "/devices", nil, 200).raw, owner.do("GET", "/audit", nil, 200).raw}
	for i, raw := range answers {
		if bytes.Contains(raw, []byte(rdpPassword)) || bytes.Contains(raw, []byte("frontdesk-user")) {
			t.Fatalf("answer %d holds the sign-in: %s", i, raw)
		}
	}
	// It is in the database only sealed.
	var sealed []byte
	if err := hn.s.db.QueryRow(context.Background(), `SELECT gateway_secret FROM devices WHERE id=$1`, id).Scan(&sealed); err != nil {
		t.Fatal(err)
	}
	if sealed == nil || bytes.Contains(sealed, []byte(rdpPassword)) || bytes.Contains(sealed, []byte("frontdesk-user")) {
		t.Fatalf("stored as %q", sealed)
	}
	opened, err := hn.s.sealer.Open("gateway", sealed)
	if err != nil || !bytes.Contains(opened, []byte(rdpPassword)) {
		t.Fatalf("cannot be opened again: %v %q", err, opened)
	}

	// The audit line says what was added and where it points.
	audit := string(answers[3])
	if !strings.Contains(audit, "device.added") || !strings.Contains(audit, "192.0.2.10") {
		t.Fatalf("audit: %s", audit)
	}

	// VNC: its own port, and nothing about certificates or domains.
	res = owner.do("POST", "/devices", map[string]any{"name": "Lab VNC", "group_id": group, "connection": "vnc", "host": "lab.example.net", "password": "vnc-pw"}, 201)
	g = gatewayOf(t, res.body)
	if g["port"] != float64(5900) || g["credentials"] != "stored" {
		t.Fatalf("vnc gateway: %v", g)
	}
	for _, key := range []string{"security", "ignore_certificate", "domain"} {
		if _, has := g[key]; has {
			t.Fatalf("vnc has %s", key)
		}
	}
	// No sign-in given: it is asked for at each connection.
	res = owner.do("POST", "/devices", map[string]any{"name": "Ask PC", "group_id": group, "connection": "rdp", "host": "192.0.2.11", "port": 3390,
		"security": "nla", "ignore_certificate": false, "domain": "OFFICE"}, 201)
	g = gatewayOf(t, res.body)
	if g["credentials"] != "ask" || g["port"] != float64(3390) || g["security"] != "nla" || g["ignore_certificate"] != false || g["domain"] != "OFFICE" {
		t.Fatalf("ask gateway: %v", g)
	}
}

func TestGatewayComputerNeedsAnAdminAndARecentProof(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	group := hn.defaultGroup(owner)
	tech, techID := hn.member(owner, "tina", "technician")
	owner.do("PUT", "/groups/"+group+"/members", map[string]any{"items": []any{map[string]any{"user_id": techID, "capabilities": []string{"view", "control"}}}}, 200)

	if res := tech.do("POST", "/devices", rdpBody(group), 403); res.code() != "ACCESS_DENIED" {
		t.Fatalf("technician: %s", res.code())
	}
	hn.advance(2 * time.Hour)
	if res := owner.do("POST", "/devices", rdpBody(group), 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatalf("old proof: %s", res.code())
	}
	hn.stepUp(owner, secret)
	id := owner.do("POST", "/devices", rdpBody(group), 201).body["id"].(string)

	// A member of the group sees it like any other device, without the sign-in.
	seen := tech.do("GET", "/devices/"+id, nil, 200)
	if seen.body["connection"] != "rdp" || bytes.Contains(seen.raw, []byte(rdpPassword)) {
		t.Fatalf("member sees %s", seen.raw)
	}
	// Changing where it points, or its sign-in, needs the recent proof too.
	hn.advance(2 * time.Hour)
	if res := owner.do("PATCH", "/devices/"+id, map[string]any{"host": "192.0.2.99"}, 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatalf("patch with an old proof: %s", res.code())
	}
	// Its name does not.
	owner.do("PATCH", "/devices/"+id, map[string]any{"name": "Reception PC"}, 200)
	hn.stepUp(owner, secret)
	res := owner.do("PATCH", "/devices/"+id, map[string]any{"host": "192.0.2.99", "port": 3391, "security": "tls", "ignore_certificate": false,
		"credentials": map[string]any{"username": "", "password": ""}}, 200)
	g := gatewayOf(t, res.body)
	if res.body["name"] != "Reception PC" || g["host"] != "192.0.2.99" || g["port"] != float64(3391) || g["security"] != "tls" || g["ignore_certificate"] != false || g["credentials"] != "ask" {
		t.Fatalf("after patch: %v", res.body)
	}
	var sealed []byte
	if err := hn.s.db.QueryRow(context.Background(), `SELECT gateway_secret FROM devices WHERE id=$1`, id).Scan(&sealed); err != nil || sealed != nil {
		t.Fatalf("the sign-in was not removed: %v %q", err, sealed)
	}
	res = owner.do("PATCH", "/devices/"+id, map[string]any{"credentials": map[string]any{"username": "u2", "password": "p2-secret"}}, 200)
	if gatewayOf(t, res.body)["credentials"] != "stored" || bytes.Contains(res.raw, []byte("p2-secret")) {
		t.Fatalf("after storing again: %s", res.raw)
	}

	// Removing it works like any device, and ends there.
	owner.do("DELETE", "/devices/"+id, nil, 204)
	owner.do("GET", "/devices/"+id, nil, 404)
}

func TestGatewayAddressRules(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	group := hn.defaultGroup(owner)
	bad := func(change map[string]any, field string) {
		t.Helper()
		body := rdpBody(group)
		for k, v := range change {
			body[k] = v
		}
		res := owner.do("POST", "/devices", body, 400)
		fields, _ := res.body["error"].(map[string]any)["fields"].(map[string]any)
		if _, ok := fields[field]; !ok {
			t.Fatalf("%v: expected a problem with %s, got %s", change, field, res.raw)
		}
	}
	// The server itself, and addresses that are never another computer.
	for _, host := range []string{"127.0.0.1", "127.8.9.1", "localhost", "::1", "[::1]", "0.0.0.0", "169.254.169.254", "fe80::1", "224.0.0.1", "", "has space", "a/b", strings.Repeat("a", 300)} {
		bad(map[string]any{"host": host}, "host")
	}
	bad(map[string]any{"port": 0}, "port")
	bad(map[string]any{"port": 70000}, "port")
	bad(map[string]any{"connection": "ssh"}, "connection")
	bad(map[string]any{"connection": "app"}, "connection")
	bad(map[string]any{"security": "none"}, "security")
	bad(map[string]any{"name": " "}, "name")
	bad(map[string]any{"group_id": "019c0000-0000-7000-8000-000000000000"}, "group_id")
	bad(map[string]any{"connection": "vnc", "domain": "OFFICE"}, "domain")
	bad(map[string]any{"username": "only-a-name", "password": ""}, "password")
	// An unknown field is refused like everywhere else.
	body := rdpBody(group)
	body["drive"] = true
	owner.do("POST", "/devices", body, 400)

	// The same rules when it is changed, and an app device has no address to change.
	id := owner.do("POST", "/devices", rdpBody(group), 201).body["id"].(string)
	owner.do("PATCH", "/devices/"+id, map[string]any{"host": "127.0.0.1"}, 400)
	app := hn.enroll(owner, group)
	res := owner.do("PATCH", "/devices/"+app.id, map[string]any{"host": "192.0.2.5"}, 400)
	if fields, _ := res.body["error"].(map[string]any)["fields"].(map[string]any); fields["host"] == nil {
		t.Fatalf("app device: %s", res.raw)
	}
	// And an app device still looks as it did.
	seen := owner.do("GET", "/devices/"+app.id, nil, 200).body
	if seen["connection"] != "app" || seen["key_protection"] != "hardware" || seen["verification_code"] == "" || seen["gateway"] != nil || seen["status"] != "OFFLINE" {
		t.Fatalf("app device: %v", seen)
	}
}

func TestCheckAddress(t *testing.T) {
	own := []netip.Addr{netip.MustParseAddr("172.17.0.2")}
	ctx := context.Background()
	for _, host := range []string{"192.168.1.20", "10.0.0.5", "192.0.2.10", "2001:db8::5", "172.17.0.3"} {
		if addrs, err := checkAddress(ctx, host, own); err != nil || len(addrs) != 1 {
			t.Errorf("%s refused: %v", host, err)
		}
	}
	for _, host := range []string{"127.0.0.1", "::1", "0.0.0.0", "::", "169.254.1.1", "fe80::1", "224.0.0.251", "ff02::1", "172.17.0.2", "::ffff:127.0.0.1", "::ffff:172.17.0.2", "localhost"} {
		if addrs, err := checkAddress(ctx, host, own); err == nil {
			t.Errorf("%s accepted as %v", host, addrs)
		}
	}
	// A name that does not resolve is refused, not passed on for guacd to try.
	if _, err := checkAddress(ctx, "no-such-host.invalid", own); err == nil {
		t.Error("a name that does not resolve was accepted")
	}
}

func TestOverviewCountsGatewayComputersApart(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	group := hn.defaultGroup(owner)
	owner.do("POST", "/devices", rdpBody(group), 201)
	hn.enroll(owner, group)
	devices := owner.do("GET", "/overview", nil, 200).body["devices"].(map[string]any)
	if devices["gateway"] != float64(1) || devices["offline"] != float64(1) || devices["online"] != float64(0) {
		t.Fatalf("overview: %v", devices)
	}
	list := owner.do("GET", "/devices?status=GATEWAY", nil, 200).body["items"].([]any)
	if len(list) != 1 || list[0].(map[string]any)["connection"] != "rdp" {
		t.Fatalf("filter: %v", list)
	}
}

// The stored sign-in belongs to the address it was stored for. A new address without a new
// sign-in would hand the old computer's password to another machine.
func TestGatewayNewAddressNeedsTheSignInAgain(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	policy := owner.do("POST", "/policies", policyBody("Remote"), 201).body["id"].(string)
	group := owner.do("POST", "/groups", map[string]any{"name": "Office", "policy_id": policy}, 201).body["id"].(string)
	id := owner.do("POST", "/devices", rdpBody(group), 201).body["id"].(string)
	hn.stepUp(owner, secret)
	for _, change := range []map[string]any{{"host": "192.0.2.99"}, {"port": 3391}} {
		res := owner.do("PATCH", "/devices/"+id, change, 400)
		if fields, _ := res.body["error"].(map[string]any)["fields"].(map[string]any); fields["credentials"] == nil {
			t.Fatalf("%v: no word about the sign-in: %v", change, res.body)
		}
	}
	if g := gatewayOf(t, owner.do("GET", "/devices/"+id, nil, 200).body); g["host"] != "192.0.2.10" {
		t.Fatalf("the address changed anyway: %v", g)
	}
	owner.do("PATCH", "/devices/"+id, map[string]any{"host": "192.0.2.99", "credentials": map[string]any{"username": "u2", "password": "p2-secret"}}, 200)
	g := gatewayOf(t, owner.do("PATCH", "/devices/"+id, map[string]any{"host": "192.0.2.100", "credentials": map[string]any{"username": "", "password": ""}}, 200).body)
	if g["credentials"] != "ask" {
		t.Fatalf("gateway: %v", g)
	}
	// Nothing is stored now, so the address may change freely.
	owner.do("PATCH", "/devices/"+id, map[string]any{"host": "192.0.2.101"}, 200)
	// Other settings never needed the sign-in again.
	owner.do("PATCH", "/devices/"+id, map[string]any{"credentials": map[string]any{"username": "u3", "password": "p3-secret"}}, 200)
	owner.do("PATCH", "/devices/"+id, map[string]any{"security": "tls", "name": "Reception"}, 200)
}
