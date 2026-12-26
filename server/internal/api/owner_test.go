package api

import (
	"bytes"
	"context"
	"crypto/sha256"
	"fmt"
	"log/slog"
	"net/url"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
)

// What an owner proves again, and the way back in when the proof is lost.

// addPasskey registers a passkey for the person behind c, whose proof must be fresh.
func (hn *harness) addPasskey(c *client) *authenticator {
	hn.t.Helper()
	key, _ := newKey(hn.t)
	phone := &authenticator{t: hn.t, key: key, origin: "http://example.com", verify: true}
	begin := c.do("POST", "/account/passkeys/options", nil, 200).body
	c.do("POST", "/account/passkeys", map[string]any{"ceremony_id": begin["ceremony_id"], "name": "Phone", "credential": phone.create(begin["options"].(map[string]any))}, 201)
	return phone
}

// signInWithPasskey gives a new browser of the passkey's owner.
func (hn *harness) signInWithPasskey(phone *authenticator) *client {
	hn.t.Helper()
	c := hn.client()
	start := c.do("POST", "/auth/passkey/options", nil, 200).body
	c.do("POST", "/auth/passkey", map[string]any{"ceremony_id": start["ceremony_id"], "credential": phone.get(start["options"].(map[string]any))}, 200)
	return c
}

// signInApp signs a desktop app in as the person behind c, whose proof must be fresh.
func (hn *harness) signInApp(c *client) (app *client, refresh string) {
	hn.t.Helper()
	verifier := strings.Repeat("v", 50)
	sum := sha256.Sum256([]byte(verifier))
	const back = "http://127.0.0.1:53124/callback"
	to, err := url.Parse(c.do("POST", "/apps/authorize", map[string]any{"client_id": "remvanta-desktop", "redirect_uri": back, "code_challenge": b64(sum[:]),
		"code_challenge_method": "S256", "state": "abc123", "app_name": "MacBook"}, 200).body["redirect_to"].(string))
	if err != nil {
		hn.t.Fatal(err)
	}
	tokens := hn.client().do("POST", "/apps/token", map[string]any{"grant_type": "authorization_code", "client_id": "remvanta-desktop",
		"code": to.Query().Get("code"), "code_verifier": verifier, "redirect_uri": back}, 200).body
	app = hn.client()
	app.header = map[string]string{accessHeader: tokens["access_token"].(string)}
	return app, tokens["refresh_token"].(string)
}

func (hn *harness) count(sql string, args ...any) (n int) {
	hn.t.Helper()
	if err := hn.s.db.QueryRow(context.Background(), sql, args...).Scan(&n); err != nil {
		hn.t.Fatal(err)
	}
	return n
}

func TestPasskeyStepUp(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	if res := owner.do("POST", "/auth/step-up/passkey/options", nil, 409); res.code() != "NO_PASSKEY" {
		t.Fatal(res.code())
	}
	phone := hn.addPasskey(owner)
	app, _ := hn.signInApp(owner)
	other := hn.signInWithPasskey(phone) // the same person in another browser
	tech, _ := hn.member(owner, "tess", "technician")
	hn.withTOTP(tech)
	hn.addPasskey(tech)

	stale := func(c *client) {
		t.Helper()
		if res := c.do("POST", "/account/passkeys/options", nil, 403); res.code() != "STEP_UP_REQUIRED" {
			t.Fatal(res.code())
		}
	}
	begin := func(c *client) (any, map[string]any) {
		t.Helper()
		body := c.do("POST", "/auth/step-up/passkey/options", nil, 200).body
		return body["ceremony_id"], body["options"].(map[string]any)
	}
	finish := func(c *client, ceremony any, credential map[string]any, want int) response {
		t.Helper()
		return c.do("POST", "/auth/step-up/passkey", map[string]any{"ceremony_id": ceremony, "credential": credential}, want)
	}

	hn.advance(11 * time.Minute)
	stale(owner)
	id, options := begin(owner)
	allowed := options["allowCredentials"].([]any)
	if options["userVerification"] != "required" || len(allowed) != 1 || allowed[0].(map[string]any)["id"] != b64(phone.id) {
		t.Fatalf("options: %v", options)
	}
	// A passkey that is asked for by name need not say whose it is.
	answer := phone.get(options)
	delete(answer["response"].(map[string]any), "userHandle")
	res := finish(owner, id, answer, 200)
	if until, err := time.Parse(time.RFC3339, res.body["verified_until"].(string)); err != nil || !until.Equal(hn.clock().Add(10*time.Minute)) {
		t.Fatalf("verified until %v", res.body)
	}
	owner.do("POST", "/account/passkeys/options", nil, 200)
	stale(other) // the proof counts for the browser that gave it, and for no other
	line := owner.do("GET", "/audit?event=auth.step_up", nil, 200).body["items"].([]any)[0].(map[string]any)
	if line["outcome"] != "success" || line["metadata"].(map[string]any)["method"] != "passkey" || line["actor_name"] != "owner" {
		t.Fatalf("audit: %v", line)
	}
	if n := hn.count(`SELECT count(*) FROM passkeys WHERE last_used_at=$1`, hn.clock()); n != 1 {
		t.Fatal("the time of use was not stored")
	}
	finish(owner, id, answer, 400) // it works once

	// Only the sign-in that asked can finish it, and the answer to one question is not one to another.
	hn.advance(11 * time.Minute)
	id, options = begin(owner)
	answer = phone.get(options)
	for _, c := range []*client{other, tech} {
		if res := finish(c, id, answer, 400); res.body["error"].(map[string]any)["fields"].(map[string]any)["ceremony_id"] != "Start again." {
			t.Fatalf("%v", res.body)
		}
	}
	hn.client().do("POST", "/auth/passkey", map[string]any{"ceremony_id": id, "credential": answer}, 400) // no sign-in either
	signIn := hn.client().do("POST", "/auth/passkey/options", nil, 200).body
	finish(owner, signIn["ceremony_id"], phone.get(signIn["options"].(map[string]any)), 400)
	ofTess := tech.do("POST", "/auth/step-up/passkey/options", nil, 200).body
	finish(owner, ofTess["ceremony_id"], phone.get(ofTess["options"].(map[string]any)), 400)
	finish(owner, "nonsense", answer, 400)
	stale(owner)
	hn.advance(6 * time.Minute)
	finish(owner, id, answer, 400) // five minutes are over
	stale(owner)

	// An app's token cannot, and gets no question either.
	if _, err := hn.s.db.Exec(context.Background(), `UPDATE app_tokens SET access_expires_at=$1`, hn.clock().Add(time.Hour)); err != nil {
		t.Fatal(err)
	}
	app.do("GET", "/me", nil, 200)
	app.do("POST", "/auth/step-up/passkey/options", nil, 403)
	app.do("POST", "/auth/step-up/passkey", map[string]any{"ceremony_id": "x", "credential": map[string]any{}}, 403)

	// Wrong answers are refused alike and count together with wrong codes.
	attempt := func(change func(*authenticator)) {
		t.Helper()
		id, options := begin(owner)
		copy := *phone
		change(&copy)
		if res := finish(owner, id, copy.get(options), 401); res.code() != "INVALID_CREDENTIALS" {
			t.Fatal(res.code())
		}
	}
	attempt(func(a *authenticator) { a.verify = false })
	attempt(func(a *authenticator) { a.counter = 0 }) // a copy of the passkey
	attempt(func(a *authenticator) { a.origin = "http://evil.example" })
	attempt(func(a *authenticator) { a.key, _ = newKey(t) })
	attempt(func(a *authenticator) { a.id = bytes.Repeat([]byte{7}, 32) })
	attempt(func(a *authenticator) { a.userID = bytes.Repeat([]byte{1}, 16) })
	id, _ = begin(owner)
	finish(owner, id, map[string]any{}, 401)
	stale(owner)
	if n := hn.count(`SELECT count(*) FROM audit_events WHERE event='auth.step_up' AND outcome='failure' AND metadata->>'method'='passkey'`); n != 7 {
		t.Fatalf("%d failures in the log", n)
	}
	for range hn.s.set().Security.SignInAttempts - 7 {
		owner.do("POST", "/auth/step-up", map[string]any{"code": "000000"}, 401)
	}
	id, options = begin(owner)
	if res := finish(owner, id, phone.get(options), 429); res.header.Get("Retry-After") == "" {
		t.Fatal("no Retry-After")
	}
	owner.do("POST", "/auth/step-up", map[string]any{"code": hn.totp(secret)}, 429)
	hn.advance(16 * time.Minute)
	id, options = begin(owner)
	finish(owner, id, phone.get(options), 200)

	// A passkey removed in between proves nothing any more.
	id, options = begin(owner)
	answer = phone.get(options)
	owner.do("DELETE", "/account/passkeys/"+owner.do("GET", "/account/passkeys", nil, 200).body["items"].([]any)[0].(map[string]any)["id"].(string), nil, 204)
	finish(owner, id, answer, 401)
}

func TestPasskeyDoesNotReplaceTheSecondStepOfAnOwner(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	phone := hn.addPasskey(owner)
	if _, err := hn.s.db.Exec(context.Background(), `UPDATE users SET totp_secret=NULL`); err != nil {
		t.Fatal(err)
	}
	c := hn.signInWithPasskey(phone)
	if status := c.do("GET", "/me", nil, 200).body["status"]; status != "mfa_setup_required" {
		t.Fatalf("status %v", status)
	}
	if res := c.do("POST", "/auth/step-up/passkey/options", nil, 403); res.code() != "MFA_SETUP_REQUIRED" {
		t.Fatal(res.code())
	}
}

func TestChangesOfPoliciesAndGroupsNeedAFreshProof(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	_, techID := hn.member(owner, "tess", "technician")
	policy := owner.do("POST", "/policies", policyBody("Support"), 201).body["id"].(string)
	group := owner.do("POST", "/groups", map[string]any{"name": "Office", "policy_id": policy}, 201).body["id"].(string)
	spare := owner.do("POST", "/groups", map[string]any{"name": "Spare", "policy_id": policy}, 201).body["id"].(string)

	change := policyBody("Support")
	change["allowed_capabilities"], change["unattended_allowed"], change["unattended_clipboard_allowed"] = []string{"view", "control", "files", "browse"}, true, false
	calls := []struct {
		method, path string
		body         any
		want         int
	}{
		{"POST", "/policies", policyBody("Open door"), 201},
		{"PATCH", "/policies/" + policy, change, 200},
		{"POST", "/groups", map[string]any{"name": "Other", "policy_id": policy}, 201},
		{"PATCH", "/groups/" + group, map[string]any{"name": "Office 2", "policy_id": policy}, 200},
		{"PUT", "/groups/" + group + "/members", map[string]any{"items": []any{map[string]any{"user_id": techID, "capabilities": []string{"view"}}}}, 200},
		{"DELETE", "/groups/" + spare, nil, 204},
		{"POST", "/users", map[string]any{"username": "second", "role": "owner"}, 201}, // who could then give every proof
	}
	owner.header = map[string]string{"If-Match": "1"}
	hn.advance(11 * time.Minute)
	before := hn.count(`SELECT count(*) FROM audit_events`)
	for _, c := range calls {
		if res := owner.do(c.method, c.path, c.body, 403); res.code() != "STEP_UP_REQUIRED" {
			t.Fatalf("%s %s: %s", c.method, c.path, res.code())
		}
	}
	if hn.count(`SELECT count(*) FROM audit_events`) != before || hn.count(`SELECT count(*) FROM groups`) != 3 || hn.count(`SELECT count(*) FROM policies`) != 2 ||
		hn.count(`SELECT count(*) FROM users`) != 2 {
		t.Fatal("something was changed without a fresh proof")
	}
	owner.do("GET", "/policies", nil, 200) // looking needs none
	owner.do("GET", "/groups/"+group+"/members", nil, 200)
	hn.stepUp(owner, secret)
	for _, c := range calls {
		owner.do(c.method, c.path, c.body, c.want)
	}

	// The log says what a policy allows now.
	owner.header = nil
	facts := func(event string) map[string]any {
		t.Helper()
		return owner.do("GET", "/audit?event="+event, nil, 200).body["items"].([]any)[0].(map[string]any)["metadata"].(map[string]any)
	}
	if m := facts("policy.updated"); m["policy"] != "Support" || m["revision"] != "2" || m["allowed"] != "view control files browse" || m["unattended"] != "true" || m["unattended_clipboard"] != "false" {
		t.Fatalf("policy.updated: %v", m)
	}
	if m := facts("policy.created"); m["policy"] != "Open door" || m["revision"] != "1" || m["allowed"] != "view control" || m["unattended"] != "false" || m["unattended_clipboard"] != "true" {
		t.Fatalf("policy.created: %v", m)
	}
}

// resetLink runs what `remvanta reset-owner` runs.
func (hn *harness) resetLink(name string) (string, error) {
	hn.t.Helper()
	token, _, expires, err := OwnerResetLink(context.Background(), hn.s.cfg.DatabaseURL, name, hn.clock())
	if err == nil && !expires.Equal(hn.clock().Add(15*time.Minute)) {
		hn.t.Fatalf("the link is valid until %v", expires)
	}
	return token, err
}

func TestResetOwner(t *testing.T) {
	w := newBrowserWorld(t, "0.3.0")
	hn, owner := w.hn, w.owner
	const fresh = "a-new-password-for-the-owner"
	var logs bytes.Buffer
	hn.s.log = slog.New(slog.NewTextHandler(&logs, nil))

	// Everything an owner's old sign-in consists of.
	hn.stepUp(owner, w.secret)
	owner.bearer = ""
	phone := hn.addPasskey(owner)
	app, refresh := hn.signInApp(owner)
	other := hn.signInWithPasskey(phone)
	half := hn.client()
	half.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	code := owner.do("POST", "/enrollments", map[string]any{"group_id": w.group}, 201).body["code"].(string)
	owner.bearer = w.browser.token
	session := owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view", "control"}}, 201).body["id"].(string)
	w.host.expect("session.requested")
	w.host.send("session.decision", session, map[string]any{"approve": true, "capabilities": []string{"view", "control"}})
	w.host.expect("session.authorized")
	w.browser.expect("session.authorized")
	computers := hn.count(`SELECT count(*) FROM devices WHERE platform <> 'browser' AND revoked_at IS NULL`)

	first, err := hn.resetLink("")
	if err != nil {
		t.Fatal(err)
	}
	token, err := hn.resetLink(" Owner ")
	if err != nil {
		t.Fatal(err)
	}
	// Until the link is used nothing changes.
	owner.do("GET", "/users", nil, 200)
	if state := owner.do("GET", "/sessions/"+session, nil, 200).body["state"]; state == "REVOKED" {
		t.Fatal("the command ended a session")
	}

	reset := func(token, password string, want int) response {
		t.Helper()
		return hn.client().do("POST", "/owner-reset", map[string]any{"token": token, "password": password}, want)
	}
	if res := reset(first, fresh, 400); res.code() != "RESET_INVALID" { // a new link ends the one before
		t.Fatal(res.code())
	}
	if res := reset(token, "too-short", 400); res.body["error"].(map[string]any)["fields"].(map[string]any)["password"] == nil {
		t.Fatalf("%v", res.body)
	}
	// The person tried the old password too often before. The link is the way out of that too.
	for range hn.s.set().Security.SignInAttempts {
		hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": "wrong-password-1"}, 401)
	}
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 429)
	reset(token, fresh, 204)
	if res := reset(token, fresh, 400); res.code() != "RESET_INVALID" { // once
		t.Fatal(res.code())
	}

	if m := w.host.expect("session.revoked"); m.SessionID != session || m.Payload["reason"] != "user_changed" {
		t.Fatalf("the computer was told %v", m)
	}
	select {
	case <-w.browser.closed:
	case <-time.After(5 * time.Second):
		t.Fatal("the browser is still connected")
	}
	for _, c := range []*client{owner, other, app} {
		c.do("GET", "/me", nil, 401)
	}
	half.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(w.secret)}, 401)
	hn.client().do("POST", "/apps/token", map[string]any{"grant_type": "refresh_token", "client_id": "remvanta-desktop", "refresh_token": refresh}, 400)
	start := hn.client().do("POST", "/auth/passkey/options", nil, 200).body
	hn.client().do("POST", "/auth/passkey", map[string]any{"ceremony_id": start["ceremony_id"], "credential": phone.get(start["options"].(map[string]any))}, 401)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 401)
	fake := &testDevice{}
	fake.key, fake.pub = newKey(t)
	hn.client().do("POST", "/agent/enroll", hn.enrollBody(fake, code, code), 400)
	hn.client().do("POST", "/agent/auth", hn.authBody(w.browser.dev.id, w.browser.dev.key), 401)
	for _, table := range []string{"recovery_codes", "passkeys", "app_codes", "owner_resets"} {
		if n := hn.count(`SELECT count(*) FROM ` + table); n != 0 {
			t.Fatalf("%d rows left in %s", n, table)
		}
	}
	if n := hn.count(`SELECT count(*) FROM devices WHERE platform <> 'browser' AND revoked_at IS NULL`); n != computers {
		t.Fatalf("%d computers left of %d", n, computers)
	}

	// The new password signs in, and a new second step comes next.
	back := hn.client()
	if status := back.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": fresh}, 200).body["status"]; status != "mfa_setup_required" {
		t.Fatalf("status %v", status)
	}
	secret := back.do("POST", "/account/totp/setup", nil, 200).body["secret"].(string)
	back.do("POST", "/account/totp/confirm", map[string]any{"code": hn.totp(secret)}, 200)
	if s := back.do("GET", "/sessions/"+session, nil, 200).body; s["state"] != "REVOKED" || s["end_reason"] != "user_changed" {
		t.Fatalf("session: %v", s)
	}
	made := back.do("GET", "/audit?event=owner.reset_link", nil, 200).body["items"].([]any)
	if len(made) != 2 || made[0].(map[string]any)["actor_name"] != "server" || made[0].(map[string]any)["metadata"].(map[string]any)["user"] != "owner" {
		t.Fatalf("audit: %v", made)
	}
	used := back.do("GET", "/audit?event=owner.reset", nil, 200).body["items"].([]any)
	if len(used) != 1 || used[0].(map[string]any)["actor_name"] != "owner" || used[0].(map[string]any)["metadata"].(map[string]any)["ip"] != "198.51.100.7" {
		t.Fatalf("audit: %v", used)
	}
	everything := string(back.do("GET", "/audit?limit=100", nil, 200).raw) + logs.String()
	if strings.Contains(everything, token) || strings.Contains(everything, first) {
		t.Fatal("the link is in the audit log or in the server's log")
	}
}

// hold keeps others from writing to a table until the function it gives is called.
func (hn *harness) hold(table string) (release func()) {
	hn.t.Helper()
	conn, err := pgx.Connect(context.Background(), hn.s.cfg.DatabaseURL)
	if err != nil {
		hn.t.Fatal(err)
	}
	release = sync.OnceFunc(func() { conn.Close(context.Background()) }) // this ends the transaction
	hn.t.Cleanup(release)
	if _, err := conn.Exec(context.Background(), `BEGIN; LOCK TABLE `+table+` IN SHARE MODE`); err != nil {
		hn.t.Fatal(err)
	}
	return release
}

// blocked waits until so many requests wait for a lock in the database.
func (hn *harness) blocked(want int) {
	hn.t.Helper()
	n := 0
	for range 500 {
		if n = hn.count(`SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock'`); n == want {
			return
		}
		time.Sleep(10 * time.Millisecond)
	}
	hn.t.Fatalf("%d requests wait for a lock, want %d", n, want)
}

// A request that was let in before the reset must not leave anything behind after it.
func TestNothingOfTheOldSignInIsStoredAfterAReset(t *testing.T) {
	const fresh = "a-new-password-for-the-owner"
	const theirs = "the-password-of-someone-else"
	for _, tc := range []struct {
		name string
		call func(hn *harness, owner *client) func() // prepares the request and gives it
	}{
		{"a new password", func(_ *harness, owner *client) func() {
			return func() {
				owner.do("POST", "/account/password", map[string]any{"current_password": ownerPassword, "new_password": theirs}, 401)
			}
		}},
		{"a sign-in", func(hn *harness, _ *client) func() {
			c := hn.client()
			return func() {
				c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 401)
			}
		}},
		{"a passkey", func(hn *harness, owner *client) func() {
			key, _ := newKey(t)
			phone := &authenticator{t: t, key: key, origin: "http://example.com", verify: true}
			begin := owner.do("POST", "/account/passkeys/options", nil, 200).body
			body := map[string]any{"ceremony_id": begin["ceremony_id"], "name": "Phone", "credential": phone.create(begin["options"].(map[string]any))}
			return func() { owner.do("POST", "/account/passkeys", body, 401) }
		}},
		{"a code for an app", func(_ *harness, owner *client) func() {
			return func() {
				owner.do("POST", "/apps/authorize", map[string]any{"client_id": "remvanta-desktop", "redirect_uri": "http://127.0.0.1:53124/callback",
					"code_challenge": strings.Repeat("c", 43), "code_challenge_method": "S256", "state": "abc123"}, 401)
			}
		}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			hn := newHarness(t)
			owner, _, _ := hn.owner()
			token, err := hn.resetLink("")
			if err != nil {
				t.Fatal(err)
			}
			call := tc.call(hn, owner)
			release := hn.hold("recovery_codes")
			var both sync.WaitGroup
			both.Go(func() {
				hn.client().do("POST", "/owner-reset", map[string]any{"token": token, "password": fresh}, 204)
			})
			hn.blocked(1) // the reset has begun and ended nothing yet
			both.Go(call)
			hn.blocked(2) // the request was let in and checked, and is about to store
			release()
			both.Wait()
			if n := hn.count(`SELECT (SELECT count(*) FROM web_sessions WHERE revoked_at IS NULL) + (SELECT count(*) FROM passkeys) + (SELECT count(*) FROM app_codes)`); n != 0 {
				t.Fatalf("%d things of the old sign-in are left", n)
			}
			hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": theirs}, 401)
			hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": fresh}, 200)
		})
	}
}

// The other way round: the app was just being signed in when the reset came.
func TestAResetEndsAnAppThatIsJustBeingSignedIn(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	token, err := hn.resetLink("")
	if err != nil {
		t.Fatal(err)
	}
	verifier := strings.Repeat("v", 50)
	sum := sha256.Sum256([]byte(verifier))
	const back = "http://127.0.0.1:53124/callback"
	to, err := url.Parse(owner.do("POST", "/apps/authorize", map[string]any{"client_id": "remvanta-desktop", "redirect_uri": back, "code_challenge": b64(sum[:]),
		"code_challenge_method": "S256", "state": "abc123"}, 200).body["redirect_to"].(string))
	if err != nil {
		t.Fatal(err)
	}
	release := hn.hold("app_tokens")
	var both sync.WaitGroup
	var tokens map[string]any
	both.Go(func() {
		tokens = hn.client().do("POST", "/apps/token", map[string]any{"grant_type": "authorization_code", "client_id": "remvanta-desktop",
			"code": to.Query().Get("code"), "code_verifier": verifier, "redirect_uri": back}, 200).body
	})
	hn.blocked(1) // the code is taken, the sign-in is not stored yet
	both.Go(func() {
		hn.client().do("POST", "/owner-reset", map[string]any{"token": token, "password": "a-new-password-for-the-owner"}, 204)
	})
	hn.blocked(2)
	release()
	both.Wait()
	app := hn.client()
	app.header = map[string]string{accessHeader: tokens["access_token"].(string)}
	app.do("GET", "/me", nil, 401)
	hn.client().do("POST", "/apps/token", map[string]any{"grant_type": "refresh_token", "client_id": "remvanta-desktop", "refresh_token": tokens["refresh_token"]}, 400)
}

// Behind a proxy that is not trusted everybody has one address.
func TestAStrangersTriesDoNotKeepTheOwnerOut(t *testing.T) {
	hn := newHarness(t)
	hn.owner()
	token, err := hn.resetLink("")
	if err != nil {
		t.Fatal(err)
	}
	for n := range hn.s.set().Security.SignInAttempts + 2 {
		want := 400
		if n >= hn.s.set().Security.SignInAttempts {
			want = 429
		}
		hn.client().do("POST", "/owner-reset", map[string]any{"token": "not-the-token-of-any-link", "password": "a-new-password-for-the-owner"}, want)
	}
	hn.client().do("POST", "/owner-reset", map[string]any{"token": token, "password": "a-new-password-for-the-owner"}, 204)
}

func TestResetLinkRunsOutAndGuessingIsLimited(t *testing.T) {
	hn := newHarness(t)
	hn.owner()
	token, err := hn.resetLink("")
	if err != nil {
		t.Fatal(err)
	}
	reset := func(token string, want int) string {
		t.Helper()
		return hn.client().do("POST", "/owner-reset", map[string]any{"token": token, "password": "a-new-password-for-the-owner"}, want).code()
	}
	hn.advance(15*time.Minute + time.Second)
	if code := reset(token, 400); code != "RESET_INVALID" {
		t.Fatal(code)
	}
	for range hn.s.set().Security.SignInAttempts - 1 {
		reset("not-the-token-of-any-link", 400)
	}
	reset("not-the-token-of-any-link", 429)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200) // nothing changed

	// Someone who is no owner any more gets nothing from an old link.
	hn.advance(16 * time.Minute)
	if token, err = hn.resetLink(""); err != nil {
		t.Fatal(err)
	}
	if _, err := hn.s.db.Exec(context.Background(), `UPDATE users SET role='viewer'`); err != nil {
		t.Fatal(err)
	}
	if code := reset(token, 400); code != "RESET_INVALID" {
		t.Fatal(code)
	}

	hn.advance(48 * time.Hour)
	hn.s.settings.Store(func() *settings { st := *hn.s.set(); st.Backup.Automatic = false; return &st }())
	if err := hn.s.maintain(context.Background()); err != nil {
		t.Fatal(err)
	}
	if n := hn.count(`SELECT count(*) FROM owner_resets`); n != 0 {
		t.Fatalf("%d old links left", n)
	}
}

func TestResetLinkNamesTheOwner(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	hn.member(owner, "tess", "admin")
	second, secondID := hn.member(owner, "olga", "owner")
	owner.do("PATCH", "/users/"+secondID, map[string]any{"status": "disabled"}, 200)

	if _, err := hn.resetLink(""); err == nil || !strings.Contains(err.Error(), "olga (disabled), owner") {
		t.Fatalf("two owners and no name: %v", err)
	}
	for _, name := range []string{"tess", "nobody"} {
		if _, err := hn.resetLink(name); err == nil || !strings.Contains(err.Error(), fmt.Sprintf("%q", name)) {
			t.Fatalf("%s: %v", name, err)
		}
	}
	// It is for one owner: the other's sign-in is untouched. One who was disabled is back.
	token, err := hn.resetLink("olga")
	if err != nil {
		t.Fatal(err)
	}
	hn.client().do("POST", "/owner-reset", map[string]any{"token": token, "password": "olgas-new-password"}, 204)
	owner.do("GET", "/me", nil, 200)
	second.do("GET", "/me", nil, 401)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "olga", "password": "olgas-new-password"}, 200)

	if _, err := hn.s.db.Exec(context.Background(), `UPDATE users SET role='admin'`); err != nil {
		t.Fatal(err)
	}
	if _, err := hn.resetLink(""); err == nil || !strings.Contains(err.Error(), "REMVANTA_ADMIN_USERNAME") {
		t.Fatalf("no owner: %v", err)
	}
}

// A database of 0.10.0 can hold ceremonies that were just begun. They go through the update.
func TestPasskeyCeremoniesSurviveTheUpdate(t *testing.T) {
	o := newOldServer(t)
	withoutTools(t)
	insert := `INSERT INTO webauthn_ceremonies (id, user_id, kind, data, expires_at) VALUES ($1, $2, $3, '{}', now() + interval '5 minutes')`
	o.exec(insert, uuid.Must(uuid.NewV7()), nil, "sign_in")
	o.exec(insert, uuid.Must(uuid.NewV7()), o.user, "register")
	hn := startHarness(t, o.cfg)
	if n := hn.count(`SELECT count(*) FROM webauthn_ceremonies WHERE web_session_id IS NULL`); n != 2 {
		t.Fatalf("%d ceremonies after the update", n)
	}
	// The database itself refuses one that belongs to no sign-in.
	if _, err := hn.s.db.Exec(context.Background(), insert, uuid.Must(uuid.NewV7()), o.user, "step_up"); err == nil {
		t.Fatal("a step-up without a sign-in was stored")
	}
	owner, _, _ := hn.owner()
	phone := hn.addPasskey(owner)
	start := owner.do("POST", "/auth/step-up/passkey/options", nil, 200).body
	owner.do("POST", "/auth/step-up/passkey", map[string]any{"ceremony_id": start["ceremony_id"], "credential": phone.get(start["options"].(map[string]any))}, 200)
}
