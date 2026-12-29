package api

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/binary"
	"errors"
	"io"
	"log/slog"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"

	"github.com/fxamacker/cbor/v2"
)

func TestSettings(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	tech, _ := hn.member(owner, "tess", "technician")
	tech.do("GET", "/settings", nil, 403)

	all := owner.do("GET", "/settings", nil, 200).body
	security := all["security"].(map[string]any)
	if security["session_idle_minutes"] != float64(720) || security["revision"] != float64(1) || all["general"].(map[string]any)["organization_name"] != "Test Org" {
		t.Fatalf("unexpected defaults: %v", all)
	}
	change := map[string]any{"session_idle_minutes": 5, "session_max_days": 30, "sign_in_attempts": 3, "sign_in_window_minutes": 15, "step_up_minutes": 10}
	if res := owner.do("PUT", "/settings/security", change, 428); res.code() != "PRECONDITION_REQUIRED" {
		t.Fatal(res.code())
	}
	owner.header = map[string]string{"If-Match": "7"}
	if res := owner.do("PUT", "/settings/security", change, 412); res.code() != "REVISION_CONFLICT" {
		t.Fatal(res.code())
	}
	owner.header = map[string]string{"If-Match": "1"}
	bad := map[string]any{"session_idle_minutes": 1, "session_max_days": 30, "sign_in_attempts": 3, "sign_in_window_minutes": 15, "step_up_minutes": 99}
	res := owner.do("PUT", "/settings/security", bad, 400)
	fields := res.body["error"].(map[string]any)["fields"].(map[string]any)
	if fields["session_idle_minutes"] == nil || fields["step_up_minutes"] == nil || len(fields) != 2 {
		t.Fatalf("fields: %v", fields)
	}
	res = owner.do("PUT", "/settings/security", change, 200)
	if res.body["revision"] != float64(2) || res.header.Get("ETag") != "2" {
		t.Fatalf("revision after a change: %v %q", res.body["revision"], res.header.Get("ETag"))
	}
	// The old revision no longer works.
	owner.do("PUT", "/settings/security", change, 412)

	// It is in force at once: three wrong passwords block the account now.
	guesser := hn.client()
	guesser.ip = "198.51.100.60"
	for range 3 {
		guesser.do("POST", "/auth/login", map[string]any{"identifier": "tess", "password": "wrong-password-1"}, 401)
	}
	guesser.do("POST", "/auth/login", map[string]any{"identifier": "tess", "password": "tess-password-123"}, 429)

	// And a session now ends after five minutes without use.
	tech.do("GET", "/me", nil, 200)
	hn.advance(6 * time.Minute)
	tech.do("GET", "/me", nil, 401)
	owner.do("GET", "/me", nil, 401)

	// Sign in again. The organization's name is a setting too, and everyone sees it.
	owner = hn.client()
	owner.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	hn.advance(31 * time.Second)
	owner.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)
	owner.header = map[string]string{"If-Match": "1"}
	owner.do("PUT", "/settings/general", map[string]any{"organization_name": " Home Lab "}, 200)
	if org := hn.client().do("GET", "/server/info", nil, 200).body["organization"]; org != "Home Lab" {
		t.Fatalf("organization = %v", org)
	}
	owner.do("PUT", "/settings/relay", map[string]any{"host": "relay.example.net"}, 200)
	owner.do("PUT", "/settings/relay", map[string]any{"host": "bad host/x"}, 400)
	owner.do("PUT", "/settings/retention", map[string]any{"audit_days": 5, "session_days": 0}, 400)
	owner.do("PUT", "/settings/retention", map[string]any{"audit_days": 0, "session_days": 30}, 200)
	owner.do("PUT", "/settings/backup", map[string]any{"automatic": false, "keep": 3}, 200)
	owner.do("PUT", "/settings/nothing", map[string]any{}, 404)
	owner.header = nil

	events := owner.do("GET", "/audit?event=settings.updated", nil, 200).body["items"].([]any)
	if len(events) != 5 {
		t.Fatalf("%d settings.updated events, want 5", len(events))
	}

	// Changing settings needs a recent proof of identity.
	hn.advance(4 * time.Minute)
	owner.do("GET", "/me", nil, 200)
	hn.advance(4 * time.Minute)
	owner.do("GET", "/me", nil, 200)
	hn.advance(4 * time.Minute)
	owner.header = map[string]string{"If-Match": "2"}
	if res := owner.do("PUT", "/settings/relay", map[string]any{"host": ""}, 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatal(res.code())
	}

	// A restart reads the stored settings, not the defaults.
	again, err := New(context.Background(), hn.s.cfg, slog.New(slog.NewTextHandler(io.Discard, nil)))
	if err != nil {
		t.Fatal(err)
	}
	defer again.Close()
	st := again.set()
	if st.Organization != "Home Lab" || st.Security.SignInAttempts != 3 || st.Relay.Host != "relay.example.net" || st.Retention.SessionDays != 30 || st.Backup.Automatic {
		t.Fatalf("settings after a restart: %+v", st)
	}
}

func TestStepUp(t *testing.T) {
	hn := newHarness(t)
	owner, secret, codes := hn.owner()
	tech, techID := hn.member(owner, "tess", "technician")
	d := hn.enroll(owner, hn.defaultGroup(owner))

	// Right after sign-in nothing more is asked.
	owner.do("PATCH", "/users/"+techID, map[string]any{"role": "viewer"}, 200)
	hn.advance(11 * time.Minute)
	if res := owner.do("DELETE", "/devices/"+d.id, nil, 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatal(res.code())
	}
	if res := owner.do("PATCH", "/users/"+techID, map[string]any{"status": "disabled"}, 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatal(res.code())
	}
	// A name is not a dangerous change.
	owner.do("PATCH", "/users/"+techID, map[string]any{"first_name": "Tess"}, 200)

	owner.do("POST", "/auth/step-up", map[string]any{"code": "000000"}, 401)
	owner.do("POST", "/auth/step-up", map[string]any{"password": ownerPassword}, 400) // an account with two-step sign-in cannot fall back to its password
	owner.do("DELETE", "/devices/"+d.id, nil, 403)
	owner.do("POST", "/auth/step-up", map[string]any{"code": hn.totp(secret)}, 200)
	owner.do("DELETE", "/devices/"+d.id, nil, 204)

	// A recovery code works too, once.
	hn.advance(11 * time.Minute)
	owner.do("POST", "/auth/step-up", map[string]any{"recovery_code": codes[0]}, 200)
	hn.advance(11 * time.Minute)
	owner.do("POST", "/auth/step-up", map[string]any{"recovery_code": codes[0]}, 401)

	// An account without two-step sign-in proves itself with its password.
	tech = hn.client()
	tech.do("POST", "/auth/login", map[string]any{"identifier": "tess", "password": "tess-password-123"}, 200)
	tech.do("POST", "/auth/step-up", map[string]any{"code": "123456"}, 400)
	tech.do("POST", "/auth/step-up", map[string]any{"password": "not-the-password"}, 401)
	tech.do("POST", "/auth/step-up", map[string]any{"password": "tess-password-123"}, 200)

	// Guessing is limited.
	for range 10 {
		tech.do("POST", "/auth/step-up", map[string]any{"password": "not-the-password"}, 401)
	}
	tech.do("POST", "/auth/step-up", map[string]any{"password": "tess-password-123"}, 429)
}

func TestIdempotencyKeys(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	policy := owner.do("GET", "/policies", nil, 200).body["items"].([]any)[0].(map[string]any)["id"]
	group := map[string]any{"name": "Lab", "policy_id": policy}

	owner.header = map[string]string{"Idempotency-Key": "create-lab-1"}
	first := owner.do("POST", "/groups", group, 201)
	second := owner.do("POST", "/groups", group, 201)
	if first.body["id"] != second.body["id"] || second.header.Get("Idempotency-Replayed") != "true" || first.header.Get("Idempotency-Replayed") != "" {
		t.Fatalf("the repeat was not a replay: %v %v", first.body["id"], second.body["id"])
	}
	// The same key for something else is a mistake in the client.
	if res := owner.do("POST", "/groups", map[string]any{"name": "Other", "policy_id": policy}, 422); res.code() != "IDEMPOTENCY_KEY_REUSED" {
		t.Fatal(res.code())
	}
	owner.header = nil
	if n := len(owner.do("GET", "/groups", nil, 200).body["items"].([]any)); n != 2 {
		t.Fatalf("%d groups, want 2", n)
	}

	// A refused call is not remembered: fix the request and the same key works.
	owner.header = map[string]string{"Idempotency-Key": "create-lab-2"}
	owner.do("POST", "/groups", group, 409)
	owner.do("POST", "/groups", group, 409)

	// An answer with a secret in it is replayed too, and is stored sealed.
	owner.header = map[string]string{"Idempotency-Key": "invite-1"}
	invite := map[string]any{"username": "vera", "role": "viewer"}
	a := owner.do("POST", "/users", invite, 201)
	b := owner.do("POST", "/users", invite, 201)
	token := a.body["invitation_token"].(string)
	if token != b.body["invitation_token"] {
		t.Fatal("the invitation was created twice")
	}
	var stored []byte
	if err := hn.s.db.QueryRow(context.Background(), `SELECT response FROM idempotency_keys WHERE key='invite-1'`).Scan(&stored); err != nil {
		t.Fatal(err)
	}
	if bytes.Contains(stored, []byte(token)) {
		t.Fatal("the stored answer holds the invitation token in the clear")
	}

	// Keys belong to a user: someone else's same key is a different key.
	owner.header = nil
	admin, _ := hn.member(owner, "adam", "admin")
	_ = admin
	other, _ := hn.member(owner, "olga", "viewer")
	other.header = map[string]string{"Idempotency-Key": "create-lab-1"}
	other.do("POST", "/groups", group, 403)

	owner.header = map[string]string{"Idempotency-Key": "has space"}
	owner.do("POST", "/groups", group, 400)

	// After a day the key is forgotten.
	hn.advance(25 * time.Hour)
	if err := hn.s.maintain(context.Background()); err != nil {
		t.Fatal(err)
	}
	var left int
	hn.s.db.QueryRow(context.Background(), `SELECT count(*) FROM idempotency_keys`).Scan(&left) //nolint:errcheck
	if left != 0 {
		t.Fatalf("%d keys left after a day", left)
	}
}

func TestRetention(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	ctx := context.Background()
	count := func(sql string) (n int) {
		if err := hn.s.db.QueryRow(ctx, sql).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n
	}
	hn.s.settings.Store(func() *settings { st := *hn.s.set(); st.Backup.Automatic = false; return &st }())
	before := count(`SELECT count(*) FROM audit_events`)
	if before == 0 {
		t.Fatal("no audit events to start with")
	}
	hn.advance(300 * 24 * time.Hour)
	if err := hn.s.maintain(ctx); err != nil {
		t.Fatal(err)
	}
	if count(`SELECT count(*) FROM audit_events`) != before {
		t.Fatal("events younger than the retention time were removed")
	}
	if count(`SELECT count(*) FROM web_sessions`) != 0 {
		t.Fatal("expired browser sessions were kept")
	}
	// Keep the log for 30 days: the old events go, and the purge itself is recorded.
	owner = hn.client()
	owner.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	owner.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)
	owner.header = map[string]string{"If-Match": "1"}
	owner.do("PUT", "/settings/retention", map[string]any{"audit_days": 30, "session_days": 7}, 200)
	owner.do("PUT", "/settings/backup", map[string]any{"automatic": false, "keep": 7}, 200)
	if err := hn.s.maintain(ctx); err != nil {
		t.Fatal(err)
	}
	if n := count(`SELECT count(*) FROM audit_events WHERE occurred_at < now() - interval '1 second' AND event='owner.created'`); n != 0 {
		t.Fatal("an event older than 30 days was kept")
	}
	owner.header = nil
	purged := owner.do("GET", "/audit?event=retention.purged", nil, 200).body["items"].([]any)
	if len(purged) != 1 || purged[0].(map[string]any)["metadata"].(map[string]any)["audit_events"] == nil {
		t.Fatalf("the purge was not recorded: %v", purged)
	}
}

// ---------------------------------------------------------------- a passkey in software

// authenticator is a passkey that lives in the test: it does what a phone or security key
// does, with user verification, and no attestation.
type authenticator struct {
	t       *testing.T
	key     *ecdsa.PrivateKey
	id      []byte
	userID  []byte
	counter uint32
	origin  string
	verify  bool
}

func b64(b []byte) string { return base64.RawURLEncoding.EncodeToString(b) }

func (a *authenticator) clientData(typ string, options map[string]any) []byte {
	return []byte(`{"type":"` + typ + `","challenge":"` + options["challenge"].(string) + `","origin":"` + a.origin + `","crossOrigin":false}`)
}

func (a *authenticator) authData(rpID string, attested bool) []byte {
	hash := sha256.Sum256([]byte(rpID))
	flags := byte(0x01) // user present
	if a.verify {
		flags |= 0x04
	}
	out := append([]byte{}, hash[:]...)
	if attested {
		flags |= 0x40
	}
	a.counter++
	out = append(out, flags)
	out = binary.BigEndian.AppendUint32(out, a.counter)
	if attested {
		out = append(out, make([]byte, 16)...) // AAGUID: none
		out = binary.BigEndian.AppendUint16(out, uint16(len(a.id)))
		out = append(out, a.id...)
		x, y := make([]byte, 32), make([]byte, 32)
		a.key.X.FillBytes(x)
		a.key.Y.FillBytes(y)
		key, err := cbor.Marshal(map[int]any{1: 2, 3: -7, -1: 1, -2: x, -3: y})
		if err != nil {
			a.t.Fatal(err)
		}
		out = append(out, key...)
	}
	return out
}

func (a *authenticator) create(options map[string]any) map[string]any {
	a.id = make([]byte, 32)
	rand.Read(a.id) //nolint:errcheck
	userID, _ := base64.RawURLEncoding.DecodeString(options["user"].(map[string]any)["id"].(string))
	a.userID = userID
	client := a.clientData("webauthn.create", options)
	object, err := cbor.Marshal(map[string]any{"fmt": "none", "attStmt": map[string]any{}, "authData": a.authData(options["rp"].(map[string]any)["id"].(string), true)})
	if err != nil {
		a.t.Fatal(err)
	}
	return map[string]any{"id": b64(a.id), "rawId": b64(a.id), "type": "public-key", "clientExtensionResults": map[string]any{},
		"response": map[string]any{"clientDataJSON": b64(client), "attestationObject": b64(object), "transports": []string{"internal"}}}
}

func (a *authenticator) get(options map[string]any) map[string]any {
	client := a.clientData("webauthn.get", options)
	data := a.authData(options["rpId"].(string), false)
	sum := sha256.Sum256(client)
	digest := sha256.Sum256(append(append([]byte{}, data...), sum[:]...))
	sig, err := ecdsa.SignASN1(rand.Reader, a.key, digest[:])
	if err != nil {
		a.t.Fatal(err)
	}
	return map[string]any{"id": b64(a.id), "rawId": b64(a.id), "type": "public-key", "clientExtensionResults": map[string]any{},
		"response": map[string]any{"clientDataJSON": b64(client), "authenticatorData": b64(data), "signature": b64(sig), "userHandle": b64(a.userID)}}
}

func TestPasskeys(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	key, _ := newKey(t)
	phone := &authenticator{t: t, key: key, origin: "http://example.com", verify: true}

	begin := owner.do("POST", "/account/passkeys/options", nil, 200).body
	options := begin["options"].(map[string]any)
	selection := options["authenticatorSelection"].(map[string]any)
	if selection["userVerification"] != "required" || selection["residentKey"] != "required" || options["rp"].(map[string]any)["id"] != "example.com" {
		t.Fatalf("options: %v", options)
	}
	credential := phone.create(options)
	added := owner.do("POST", "/account/passkeys", map[string]any{"ceremony_id": begin["ceremony_id"], "name": "Phone", "credential": credential}, 201)
	// A ceremony is finished once.
	owner.do("POST", "/account/passkeys", map[string]any{"ceremony_id": begin["ceremony_id"], "name": "Phone", "credential": credential}, 400)
	if items := owner.do("GET", "/account/passkeys", nil, 200).body["items"].([]any); len(items) != 1 || items[0].(map[string]any)["name"] != "Phone" {
		t.Fatalf("passkeys: %v", items)
	}

	// Sign in with it: no username, no password, no code, and the session is complete.
	browser := hn.client()
	start := browser.do("POST", "/auth/passkey/options", nil, 200).body
	res := browser.do("POST", "/auth/passkey", map[string]any{"ceremony_id": start["ceremony_id"], "credential": phone.get(start["options"].(map[string]any))}, 200)
	if res.body["status"] != "authenticated" || res.body["user"].(map[string]any)["username"] != "owner" {
		t.Fatalf("sign-in: %v", res.body)
	}
	browser.do("GET", "/users", nil, 200)
	last := owner.do("GET", "/audit?event=auth.login", nil, 200).body["items"].([]any)[0].(map[string]any)
	if last["metadata"].(map[string]any)["method"] != "passkey" {
		t.Fatalf("audit: %v", last)
	}

	// An answer for another site, a wrong signature, and an answer without user verification are all refused alike.
	attempt := func(change func(*authenticator)) {
		t.Helper()
		start := hn.client().do("POST", "/auth/passkey/options", nil, 200).body
		copy := *phone
		change(&copy)
		res := hn.client().do("POST", "/auth/passkey", map[string]any{"ceremony_id": start["ceremony_id"], "credential": copy.get(start["options"].(map[string]any))}, 401)
		if res.code() != "INVALID_CREDENTIALS" {
			t.Fatal(res.code())
		}
		phone.counter = copy.counter
	}
	attempt(func(a *authenticator) { a.origin = "http://evil.example" })
	attempt(func(a *authenticator) { a.key, _ = newKey(t) })
	attempt(func(a *authenticator) { a.verify = false })
	attempt(func(a *authenticator) { a.userID = bytes.Repeat([]byte{1}, 16) })

	// An answer cannot be used for a second ceremony.
	one := hn.client().do("POST", "/auth/passkey/options", nil, 200).body
	answer := phone.get(one["options"].(map[string]any))
	hn.client().do("POST", "/auth/passkey", map[string]any{"ceremony_id": one["ceremony_id"], "credential": answer}, 200)
	two := hn.client().do("POST", "/auth/passkey/options", nil, 200).body
	hn.client().do("POST", "/auth/passkey", map[string]any{"ceremony_id": two["ceremony_id"], "credential": answer}, 401)
	hn.client().do("POST", "/auth/passkey", map[string]any{"ceremony_id": one["ceremony_id"], "credential": answer}, 400)

	// Adding and removing need a recent proof of identity.
	id := added.body["id"].(string)
	hn.advance(11 * time.Minute)
	owner.do("POST", "/account/passkeys/options", nil, 403)
	owner.do("DELETE", "/account/passkeys/"+id, nil, 403)
	hn.stepUp(owner, secret)
	browser.do("DELETE", "/account/passkeys/"+id, nil, 403) // that browser's proof is old too
	owner.do("DELETE", "/account/passkeys/"+id, nil, 204)
	owner.do("DELETE", "/account/passkeys/"+id, nil, 404)
	gone := hn.client().do("POST", "/auth/passkey/options", nil, 200).body
	hn.client().do("POST", "/auth/passkey", map[string]any{"ceremony_id": gone["ceremony_id"], "credential": phone.get(gone["options"].(map[string]any))}, 401)
}

// ---------------------------------------------------------------- app sign-in

func TestAppSignIn(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	tech, techID := hn.member(owner, "tess", "technician")

	verifier := strings.Repeat("v", 50)
	sum := sha256.Sum256([]byte(verifier))
	request := func() map[string]any {
		return map[string]any{"client_id": "remvanta-desktop", "redirect_uri": "http://127.0.0.1:53124/callback", "code_challenge": b64(sum[:]),
			"code_challenge_method": "S256", "state": "abc123", "app_name": "Tess's MacBook"}
	}
	// Only a loopback address may receive the code.
	for _, uri := range []string{"https://evil.example/callback", "http://localhost:53124/callback", "http://127.0.0.1/callback", "http://10.0.0.5:8000/x", "remvanta://callback"} {
		body := request()
		body["redirect_uri"] = uri
		tech.do("POST", "/apps/authorize", body, 400)
	}
	code := func() string {
		t.Helper()
		to, err := url.Parse(tech.do("POST", "/apps/authorize", request(), 200).body["redirect_to"].(string))
		if err != nil || to.Host != "127.0.0.1:53124" || to.Query().Get("state") != "abc123" {
			t.Fatalf("redirect: %v %v", to, err)
		}
		return to.Query().Get("code")
	}
	exchange := func(code, verifier string, want int) response {
		t.Helper()
		return hn.client().do("POST", "/apps/token", map[string]any{"grant_type": "authorization_code", "client_id": "remvanta-desktop",
			"code": code, "code_verifier": verifier, "redirect_uri": "http://127.0.0.1:53124/callback"}, want)
	}
	// A wrong verifier gets nothing, and the code is spent by the attempt.
	stolen := code()
	exchange(stolen, strings.Repeat("x", 50), 400)
	exchange(stolen, verifier, 400)

	good := code()
	tokens := exchange(good, verifier, 200).body
	exchange(good, verifier, 400)
	if tokens["token_type"] != "Bearer" || tokens["expires_in"] != float64(900) {
		t.Fatalf("tokens: %v", tokens)
	}

	app := hn.client()
	app.header = map[string]string{accessHeader: tokens["access_token"].(string)}
	if me := app.do("GET", "/me", nil, 200).body; me["user"].(map[string]any)["username"] != "tess" || me["status"] != "authenticated" {
		t.Fatalf("me: %v", me)
	}
	app.do("GET", "/devices", nil, 200)
	app.do("GET", "/users", nil, 403) // the app has the user's role, no more
	// An app's token never counts as a fresh proof of identity, and cannot allow another app.
	app.do("POST", "/account/passkeys/options", nil, 403)
	app.do("POST", "/apps/authorize", request(), 403)
	if items := tech.do("GET", "/account/apps", nil, 200).body["items"].([]any); len(items) != 1 || items[0].(map[string]any)["app_name"] != "Tess's MacBook" {
		t.Fatalf("apps: %v", items)
	}

	// The access token is short. The refresh token gives a new pair and then stops working.
	hn.advance(16 * time.Minute)
	app.do("GET", "/me", nil, 401)
	refresh := func(token any, want int) response {
		t.Helper()
		return hn.client().do("POST", "/apps/token", map[string]any{"grant_type": "refresh_token", "refresh_token": token}, want)
	}
	second := refresh(tokens["refresh_token"], 200).body
	app.header[accessHeader] = second["access_token"].(string)
	app.do("GET", "/me", nil, 200)

	// The first refresh token shows up again: someone has a copy. The whole sign-in ends.
	refresh(tokens["refresh_token"], 400)
	app.do("GET", "/me", nil, 401)
	refresh(second["refresh_token"], 400)
	if items := tech.do("GET", "/account/apps", nil, 200).body["items"].([]any); len(items) != 0 {
		t.Fatalf("apps after reuse: %v", items)
	}
	reused := owner.do("GET", "/audit?event=auth.app_token_reused", nil, 200).body["items"].([]any)
	if len(reused) != 1 || reused[0].(map[string]any)["outcome"] != "denied" {
		t.Fatalf("audit: %v", reused)
	}

	// Sign in again; the app signs itself out.
	tech = hn.client()
	tech.do("POST", "/auth/login", map[string]any{"identifier": "tess", "password": "tess-password-123"}, 200)
	tokens = exchange(code(), verifier, 200).body
	app.header[accessHeader] = tokens["access_token"].(string)
	app.do("DELETE", "/account/apps/current", nil, 204)
	app.do("GET", "/me", nil, 401)
	refresh(tokens["refresh_token"], 400)

	// The person signs an app out from the console, and a role change ends app sign-ins.
	tokens = exchange(code(), verifier, 200).body
	app.header[accessHeader] = tokens["access_token"].(string)
	id := tech.do("GET", "/account/apps", nil, 200).body["items"].([]any)[0].(map[string]any)["id"].(string)
	owner.do("DELETE", "/account/apps/"+id, nil, 404) // not the owner's to end
	tech.do("DELETE", "/account/apps/"+id, nil, 204)
	app.do("GET", "/me", nil, 401)

	tokens = exchange(code(), verifier, 200).body
	app.header[accessHeader] = tokens["access_token"].(string)
	app.do("GET", "/me", nil, 200)
	hn.stepUp(owner, secret)
	owner.do("PATCH", "/users/"+techID, map[string]any{"role": "viewer"}, 200)
	app.do("GET", "/me", nil, 401)
	refresh(tokens["refresh_token"], 400)

	// Allowing an app needs a recent proof of identity.
	tech = hn.client()
	tech.do("POST", "/auth/login", map[string]any{"identifier": "tess", "password": "tess-password-123"}, 200)
	hn.advance(11 * time.Minute)
	if res := tech.do("POST", "/apps/authorize", request(), 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatal(res.code())
	}
}

// ---------------------------------------------------------------- backup

func TestDeletingABackup(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	admin, _ := hn.member(owner, "adam", "admin")
	tech, _ := hn.member(owner, "tess", "technician")
	adminSecret := hn.withTOTP(admin)
	dir := backupDir(hn.s.cfg.DataDir)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	const one, two = "remvanta-manual-20260101-100000.tar", "remvanta-update-20260102-100000-2.tar"
	for _, name := range []string{one, two, "notes.txt"} {
		if err := os.WriteFile(filepath.Join(dir, name), []byte("x"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	key := filepath.Join(hn.s.cfg.DataDir, "secrets", "master.key")
	tech.do("DELETE", "/backups/"+one, nil, 403)
	hn.client().do("DELETE", "/backups/"+one, nil, 401)
	hn.stepUp(owner, secret)
	// Nothing but a backup can be reached.
	for _, name := range []string{"notes.txt", "..%2Fsecrets%2Fmaster.key", "remvanta-auto-20260101-100000.tar", "%2e%2e"} {
		owner.do("DELETE", "/backups/"+name, nil, 404)
	}
	owner.do("DELETE", "/backups/"+one, nil, 204)
	owner.do("DELETE", "/backups/"+one, nil, 404)
	// An admin too, and only after proving again who it is.
	hn.advance(20 * time.Minute)
	admin.do("DELETE", "/backups/"+two, nil, 403)
	hn.stepUp(admin, adminSecret)
	admin.do("DELETE", "/backups/"+two, nil, 204)
	if left := owner.do("GET", "/backups", nil, 200).body["items"].([]any); len(left) != 0 {
		t.Fatalf("left: %v", left)
	}
	for _, path := range []string{key, filepath.Join(dir, "notes.txt")} {
		if _, err := os.Stat(path); err != nil {
			t.Fatal(err)
		}
	}
	lines := owner.do("GET", "/audit?event=backup.deleted", nil, 200).body["items"].([]any)
	if len(lines) != 2 || lines[1].(map[string]any)["metadata"].(map[string]any)["file"] != one {
		t.Fatalf("audit: %v", lines)
	}
}

func TestBackup(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	admin, _ := hn.member(owner, "adam", "admin")
	list := owner.do("GET", "/backups", nil, 200).body
	if len(list["items"].([]any)) != 0 {
		t.Fatalf("backups on a new server: %v", list)
	}
	admin.do("POST", "/backups", nil, 403) // only an owner makes one by hand

	// pg_dump must be at least as new as the server. Where it is missing or older, this
	// part is covered by the image's smoke test instead.
	if _, err := exec.LookPath("pg_dump"); err != nil {
		if list["available"] != false {
			t.Fatal("available must be false without pg_dump")
		}
		owner.do("POST", "/backups", nil, 503)
		t.Skip("pg_dump is not installed")
	}
	if err := exec.Command("pg_dump", "--schema-only", "--dbname="+hn.s.cfg.DatabaseURL).Run(); err != nil {
		t.Skip("this pg_dump cannot read the test database (older than the server?)")
	}
	created := owner.do("POST", "/backups", nil, 201).body
	if created["kind"] != "manual" || created["size_bytes"].(float64) < 1000 {
		t.Fatalf("backup: %v", created)
	}
	path := filepath.Join(hn.s.cfg.DataDir, "backups", created["name"].(string))
	info, err := os.Stat(path)
	// Windows has no such file modes; the server itself only runs on Linux.
	if err != nil || (runtime.GOOS != "windows" && info.Mode().Perm() != 0o600) {
		t.Fatalf("backup file: %v %v", info, err)
	}
	file, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	dir := t.TempDir()
	manifest, err := ReadBackup(file, dir)
	if err != nil || manifest.Schema != SchemaVersion() || manifest.Format != 1 {
		t.Fatalf("manifest: %+v %v", manifest, err)
	}
	want, _ := os.ReadFile(filepath.Join(hn.s.cfg.DataDir, "secrets", "master.key"))
	got, _ := os.ReadFile(filepath.Join(dir, "master.key"))
	if !bytes.Equal(want, got) || len(got) != 32 {
		t.Fatal("the backup does not hold the server's key")
	}
	if dump, err := os.ReadFile(filepath.Join(dir, "database.dump")); err != nil || !bytes.HasPrefix(dump, []byte("PGDMP")) {
		t.Fatalf("the backup does not hold a database dump: %v", err)
	}
	// Something that is not a backup is refused.
	if _, err := ReadBackup(strings.NewReader("not a tar file at all, just text that is long enough to be read as a header"+strings.Repeat(" ", 600)), t.TempDir()); err == nil {
		t.Fatal("garbage was accepted as a backup")
	}

	// Every day one automatic backup; only the newest are kept; ones made by hand stay.
	owner.header = map[string]string{"If-Match": "1"}
	owner.do("PUT", "/settings/backup", map[string]any{"automatic": true, "keep": 2}, 200)
	owner.header = nil
	for range 4 {
		hn.advance(24*time.Hour + time.Minute)
		if err := hn.s.maintain(context.Background()); err != nil {
			t.Fatal(err)
		}
	}
	owner = hn.client()
	owner.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	owner.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)
	kinds := map[string]int{}
	for _, item := range owner.do("GET", "/backups", nil, 200).body["items"].([]any) {
		kinds[item.(map[string]any)["kind"].(string)]++
	}
	if kinds["auto"] != 2 || kinds["manual"] != 1 {
		t.Fatalf("backups kept: %v", kinds)
	}
	hn.advance(11 * time.Minute)
	if res := owner.do("POST", "/backups", nil, 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatal(res.code())
	}

	// Restore the first backup: what was made after it is gone, what was in it is back, and
	// the keys still open the owner's two-step secret.
	hn.stepUp(owner, secret)
	owner.do("POST", "/users", map[string]any{"username": "later", "role": "viewer"}, 201)
	hn.s.Close()
	again, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer again.Close()
	if _, err := StageRestore(again, hn.s.cfg.DataDir); err != nil {
		t.Fatal(err)
	}
	os.WriteFile(filepath.Join(hn.s.cfg.DataDir, "secrets", "signing.key"), bytes.Repeat([]byte{9}, 32), 0o600) //nolint:errcheck
	if !RestorePending(hn.s.cfg.DataDir) {
		t.Fatal("no restore is pending")
	}
	if err := ApplyRestore(context.Background(), hn.s.cfg.DatabaseURL, hn.s.cfg.DataDir); err != nil {
		t.Fatal(err)
	}
	if RestorePending(hn.s.cfg.DataDir) {
		t.Fatal("the restore is still pending")
	}
	restored, err := New(context.Background(), hn.s.cfg, slog.New(slog.NewTextHandler(io.Discard, nil)))
	if err != nil {
		t.Fatal(err)
	}
	hn.s, hn.h = restored, restored.Handler()
	restored.now = hn.clock
	owner = hn.client()
	owner.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	hn.advance(31 * time.Second)
	owner.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)
	names := map[string]bool{}
	for _, u := range owner.do("GET", "/users", nil, 200).body["items"].([]any) {
		names[u.(map[string]any)["username"].(string)] = true
	}
	if !names["adam"] || names["later"] {
		t.Fatalf("users after the restore: %v", names)
	}
	if kept, _ := filepath.Glob(filepath.Join(hn.s.cfg.DataDir, "secrets.before-restore-*", "signing.key")); len(kept) != 1 {
		t.Fatal("the replaced key was not kept")
	}

	// A failed restore leaves the data alone.
	restored.Close()
	bad := filepath.Join(pendingDir(hn.s.cfg.DataDir))
	os.MkdirAll(bad, 0o700)                                                          //nolint:errcheck
	os.WriteFile(filepath.Join(bad, "manifest.json"), []byte(`{"format":1}`), 0o600) //nolint:errcheck
	os.WriteFile(filepath.Join(bad, "database.dump"), []byte("not a dump"), 0o600)   //nolint:errcheck
	if err := ApplyRestore(context.Background(), hn.s.cfg.DatabaseURL, hn.s.cfg.DataDir); err == nil {
		t.Fatal("a broken dump was applied")
	}
	if RestorePending(hn.s.cfg.DataDir) {
		t.Fatal("a failed restore would be tried again at every start")
	}
	intact, err := New(context.Background(), hn.s.cfg, slog.New(slog.NewTextHandler(io.Discard, nil)))
	if err != nil {
		t.Fatal(err)
	}
	var users int
	if err := intact.db.QueryRow(context.Background(), `SELECT count(*) FROM users`).Scan(&users); err != nil || users != 2 {
		t.Fatalf("users after a failed restore: %d %v", users, err)
	}

	// From here: a restore that is interrupted. The server now has a third user and its own
	// keys; the backup has two users and the keys from when it was made.
	quiet := slog.New(slog.NewTextHandler(io.Discard, nil))
	ctx := context.Background()
	dataDir, dbURL := hn.s.cfg.DataDir, hn.s.cfg.DatabaseURL
	if _, err := intact.db.Exec(ctx, `INSERT INTO users (id, tenant_id, username, display_name, role, status, password_hash)
		SELECT gen_random_uuid(), tenant_id, 'newest', 'Newest', 'viewer', 'active', password_hash FROM users LIMIT 1`); err != nil {
		t.Fatal(err)
	}
	intact.Close()
	secretsOf := func() string {
		data, _ := os.ReadFile(filepath.Join(dataDir, "secrets", "signing.key"))
		return string(data)
	}
	usersOf := func() int {
		t.Helper()
		srv, err := New(ctx, hn.s.cfg, quiet)
		if err != nil {
			t.Fatal(err)
		}
		defer srv.Close()
		var n int
		if err := srv.db.QueryRow(ctx, `SELECT count(*) FROM users`).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n
	}
	stage := func() {
		t.Helper()
		file, err := os.Open(path)
		if err != nil {
			t.Fatal(err)
		}
		defer file.Close()
		if _, err := StageRestore(file, dataDir); err != nil {
			t.Fatal(err)
		}
	}
	backupKey := secretsOf() // the last restore left the backup's key in place
	t.Cleanup(func() { restoreInterrupt = func(string) error { return nil } })

	for _, step := range []string{"prepared", "state-written", "old-database-aside", "database-switched", "old-keys-aside", "keys-switched"} {
		// The server in use: three users and a key of its own.
		ownKey := strings.Repeat(step[:1], 32)
		os.WriteFile(filepath.Join(dataDir, "secrets", "signing.key"), []byte(ownKey), 0o600) //nolint:errcheck
		if n := usersOf(); n != 3 {
			t.Fatalf("%s: users before the restore: %d", step, n)
		}
		stage()
		restoreInterrupt = func(at string) error {
			if at == step {
				return errors.New("power cut")
			}
			return nil
		}
		if err := ApplyRestore(ctx, dbURL, dataDir); err == nil {
			t.Fatalf("%s: the interruption did not stop the restore", step)
		}
		restoreInterrupt = func(string) error { return nil }

		if step == "prepared" {
			// Nothing in use was touched: the old pair serves, and the restore is not tried again.
			if RestoreUnfinished(dataDir) || RestorePending(dataDir) {
				t.Fatalf("%s: a restore that never began its switch is still waiting", step)
			}
			if n := usersOf(); n != 3 || secretsOf() != ownKey {
				t.Fatalf("%s: the data in use changed: %d users", step, n)
			}
			continue
		}
		// The switch had begun. The server refuses to start on what may be a mixed pair.
		if !RestoreUnfinished(dataDir) {
			t.Fatalf("%s: nothing says that a restore is unfinished", step)
		}
		if srv, err := New(ctx, hn.s.cfg, quiet); err == nil {
			srv.Close()
			t.Fatalf("%s: the server started in the middle of a restore", step)
		}
		// The next start finishes it: the backup's users with the backup's key.
		if err := ApplyRestore(ctx, dbURL, dataDir); err != nil {
			t.Fatalf("%s: finishing the restore: %v", step, err)
		}
		if n := usersOf(); n != 2 || secretsOf() != backupKey {
			t.Fatalf("%s: after finishing: %d users, backup key in place: %v", step, n, secretsOf() == backupKey)
		}
		if RestoreUnfinished(dataDir) || RestorePending(dataDir) {
			t.Fatalf("%s: the restore is not marked as done", step)
		}
		// Back to three users for the next round.
		srv, err := New(ctx, hn.s.cfg, quiet)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := srv.db.Exec(ctx, `INSERT INTO users (id, tenant_id, username, display_name, role, status, password_hash)
			SELECT gen_random_uuid(), tenant_id, 'newest', 'Newest', 'viewer', 'active', password_hash FROM users LIMIT 1`); err != nil {
			t.Fatal(err)
		}
		srv.Close()
	}

	// A restore the server never started on is undone at the next start: the old pair is back.
	ownKey := strings.Repeat("u", 32)
	os.WriteFile(filepath.Join(dataDir, "secrets", "signing.key"), []byte(ownKey), 0o600) //nolint:errcheck
	stage()
	if err := ApplyRestore(ctx, dbURL, dataDir); err != nil {
		t.Fatal(err)
	}
	if secretsOf() != backupKey || !RestoreUnfinished(dataDir) {
		t.Fatal("the restored pair is not in place, waiting to be confirmed")
	}
	if err := ApplyRestore(ctx, dbURL, dataDir); err == nil {
		t.Fatal("an unconfirmed restore was kept without a word")
	}
	if RestoreUnfinished(dataDir) || secretsOf() != ownKey {
		t.Fatal("the pair from before the restore was not put back")
	}
	if n := usersOf(); n != 3 {
		t.Fatalf("users after the restore was undone: %d", n)
	}

	// The server started on the restored pair and was stopped while it confirmed: the old
	// database is already gone, the note that says "switched" is still there. The next start
	// must not put the old keys back under the restored database.
	stage()
	if err := ApplyRestore(ctx, dbURL, dataDir); err != nil {
		t.Fatal(err)
	}
	oldDB, _, err := openRestoreDB(ctx, dbURL)
	if err != nil {
		t.Fatal(err)
	}
	err = oldDB.exec(ctx, "DROP DATABASE "+quoteName(oldDB.old)+" WITH (FORCE)")
	oldDB.conn.Close(ctx) //nolint:errcheck
	if err != nil {
		t.Fatal(err)
	}
	if err := ApplyRestore(ctx, dbURL, dataDir); err != nil {
		t.Fatalf("a restore that was confirmed halfway: %v", err)
	}
	if RestoreUnfinished(dataDir) || secretsOf() != backupKey {
		t.Fatal("the restored database was left with the keys from before the restore")
	}
	if n := usersOf(); n != 2 {
		t.Fatalf("users after a restore confirmed halfway: %d", n)
	}
}

func TestSecondStepGuessesAreLimitedAcrossSignIns(t *testing.T) {
	hn := newHarness(t)
	_, secret, _ := hn.owner()
	limit := hn.s.set().Security.SignInAttempts
	wrong := 0
	for wrong < limit {
		c := hn.client()
		c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
		// Four wrong codes, so that this half-finished sign-in is not ended by its own count.
		for i := 0; i < 4 && wrong < limit; i++ {
			c.do("POST", "/auth/mfa", map[string]any{"code": "000000"}, 401)
			wrong++
		}
	}
	// A new sign-in with the right password, and even the right code, has to wait now.
	c := hn.client()
	c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	if res := c.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 429); res.code() != "RATE_LIMITED" {
		t.Fatal(res.code())
	}
	// After the window it works again.
	hn.advance(time.Duration(hn.s.set().Security.SignInWindowMinutes)*time.Minute + time.Second)
	c = hn.client()
	c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	c.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)
}
