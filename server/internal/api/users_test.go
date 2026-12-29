package api

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"
)

func (hn *harness) admin(owner *client, name string) (*client, string) {
	hn.t.Helper()
	adm, id := hn.member(owner, name, "admin")
	secret := adm.do("POST", "/account/totp/setup", nil, 200).body["secret"].(string)
	adm.do("POST", "/account/totp/confirm", map[string]any{"code": hn.totp(secret)}, 200)
	return adm, id
}

// ownerAgain signs the owner in on another day.
func (hn *harness) ownerAgain(secret string) *client {
	hn.t.Helper()
	hn.advance(31 * time.Second)
	c := hn.client()
	c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	c.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)
	return c
}

// send is do() for requests at the same time: it leaves the client as it is and gives the status.
func (c *client) send(method, path string, body any) int {
	payload := []byte{}
	if body != nil {
		payload, _ = json.Marshal(body)
	}
	req := httptest.NewRequest(method, "/api/v1"+path, bytes.NewReader(payload))
	req.RemoteAddr = c.ip + ":40000"
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-CSRF-Token", c.csrf)
	if c.cookie != "" {
		req.AddCookie(&http.Cookie{Name: cookieName, Value: c.cookie})
	}
	rec := httptest.NewRecorder()
	c.hn.h.ServeHTTP(rec, req)
	return rec.Code
}

func names(owner *client) string {
	var all []string
	for _, u := range owner.do("GET", "/users?limit=100", nil, 200).body["items"].([]any) {
		all = append(all, u.(map[string]any)["username"].(string))
	}
	return strings.Join(all, " ")
}

func accept(hn *harness, token any, want int) {
	hn.t.Helper()
	hn.client().do("POST", "/invitations/accept", map[string]any{"token": token, "password": "a-long-enough-password"}, want)
}

func TestANewLinkTakesThePlaceOfTheOldOne(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	invited := owner.do("POST", "/users", map[string]any{"username": "lena", "role": "technician"}, 201)
	u := invited.body["user"].(map[string]any)
	path := "/users/" + u["id"].(string)
	if u["invitation_expires_at"] == nil {
		t.Fatalf("no end of the invitation: %s", invited.raw)
	}

	// The invitation was lost, or ran out. A new one works, the old one does not.
	hn.advance(invitationTTL + time.Minute)
	owner = hn.ownerAgain(secret)
	link := owner.do("POST", path+"/link", map[string]any{}, 201)
	if link.body["kind"] != "invitation" || link.body["emailed"] != false {
		t.Fatalf("link %s", link.raw)
	}
	accept(hn, invited.body["invitation_token"], 400)
	accept(hn, link.body["token"], 204)
	lena := hn.client()
	lena.do("POST", "/auth/login", map[string]any{"identifier": "lena", "password": "a-long-enough-password"}, 200)
	if raw := string(owner.do("GET", "/users", nil, 200).raw); strings.Contains(raw, "invitation_expires_at") {
		t.Fatalf("an accepted invitation still has an end: %s", raw)
	}

	// Now it is a link for a new password. The one before it stops working, and using it ends the old sign-in.
	first := owner.do("POST", path+"/link", map[string]any{}, 201)
	second := owner.do("POST", path+"/link", map[string]any{}, 201)
	if second.body["kind"] != "password" {
		t.Fatalf("link %s", second.raw)
	}
	set := func(token any, want int) {
		t.Helper()
		hn.client().do("POST", "/auth/reset", map[string]any{"token": token, "password": "another-long-password"}, want)
	}
	set(first.body["token"], 400)
	lena.do("GET", "/me", nil, 200) // making a link changes nothing yet
	set(second.body["token"], 204)
	set(second.body["token"], 400)
	lena.do("GET", "/me", nil, 401)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "lena", "password": "another-long-password"}, 200)

	owner.do("PATCH", path, map[string]any{"status": "disabled"}, 200)
	if got := owner.do("POST", path+"/link", map[string]any{}, 409).code(); got != "USER_DISABLED" {
		t.Fatalf("got %s", got)
	}
}

func TestLinksGoOutByEmailOnlyWhenAsked(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	post := startMail(t, hn, "tls")
	saveEmail(owner, "1", map[string]any{"port": post.port, "security": "tls", "password": "x"}, 200)
	quiet := owner.do("POST", "/users", map[string]any{"username": "mona", "role": "viewer", "email": "mona@example.com", "send_email": false}, 201)
	path := "/users/" + quiet.body["user"].(map[string]any)["id"].(string)
	if quiet.body["emailed"] != false {
		t.Fatalf("sent all the same: %s", quiet.raw)
	}
	link := owner.do("POST", path+"/link", map[string]any{"send_email": true}, 201)
	// The first email there is: the one before was not sent. The page reads the name out of the link.
	if got := post.next(t); link.body["emailed"] != true || !strings.Contains(got.text, "https://remote.example.com/invite#"+link.body["token"].(string)+"/mona\r\n") {
		t.Fatalf("invitation %+v", got)
	}
	accept(hn, link.body["token"], 204)
	link = owner.do("POST", path+"/link", map[string]any{"send_email": true}, 201)
	if got := post.next(t); got.to != "mona@example.com" || !strings.Contains(got.text, "https://remote.example.com/new-password#"+link.body["token"].(string)+"\r\n") {
		t.Fatalf("new password %+v", got)
	}
}

func TestEditingAPerson(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	ownerID := owner.do("GET", "/me", nil, 200).body["user"].(map[string]any)["id"].(string)
	invited := owner.do("POST", "/users", map[string]any{"username": "lena", "role": "viewer", "email": "typo@example.com"}, 201)
	path := "/users/" + invited.body["user"].(map[string]any)["id"].(string)
	owner.do("PATCH", path, map[string]any{"email": "not an address"}, 400)

	// Names alone leave the invitation as it is. The old address may have it: a new one ends it.
	owner.do("PATCH", path, map[string]any{"first_name": "Lena", "email": "typo@example.com"}, 200)
	changed := owner.do("PATCH", path, map[string]any{"email": "lena@example.com", "last_name": "Berg"}, 200)
	if changed.body["email"] != "lena@example.com" || changed.body["display_name"] != "Lena Berg" || changed.body["invitation_expires_at"] != nil {
		t.Fatalf("changed %s", changed.raw)
	}
	accept(hn, invited.body["invitation_token"], 400)
	accept(hn, owner.do("POST", path+"/link", map[string]any{}, 201).body["token"], 204)
	lena := hn.client()
	lena.do("POST", "/auth/login", map[string]any{"identifier": "lena@example.com", "password": "a-long-enough-password"}, 200)

	// The same for a link for a new password, and nobody is signed out by a new address.
	link := owner.do("POST", path+"/link", map[string]any{}, 201)
	owner.do("PATCH", path, map[string]any{"email": ""}, 200)
	hn.client().do("POST", "/auth/reset", map[string]any{"token": link.body["token"], "password": "another-long-password"}, 400)
	if me := lena.do("GET", "/me", nil, 200).body["user"].(map[string]any); me["email"] != nil {
		t.Fatalf("me %v", me)
	}

	// An address belongs to one person, and one's own is changed on the Account page.
	hn.admin(owner, "adm")
	owner.do("PATCH", "/account", map[string]any{"email": "boss@example.com"}, 200)
	if got := owner.do("PATCH", path, map[string]any{"email": "Boss@example.com"}, 400); !strings.Contains(string(got.raw), "Another user has this address.") {
		t.Fatalf("got %s", got.raw)
	}
	owner.do("PATCH", "/users/"+ownerID, map[string]any{"email": "else@example.com"}, 400)
}

func TestAnAdminNeverReachesAnOwner(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	ownerID := owner.do("GET", "/me", nil, 200).body["user"].(map[string]any)["id"].(string)
	second := owner.do("POST", "/users", map[string]any{"username": "second", "role": "owner"}, 201).body["user"].(map[string]any)["id"].(string)
	adm, admID := hn.admin(owner, "adm")
	tech, techID := hn.member(owner, "tech", "technician")
	for _, id := range []string{ownerID, second} {
		// The address of an owner would be a way to become one.
		adm.do("PATCH", "/users/"+id, map[string]any{"email": "adm@example.com"}, 403)
		adm.do("PATCH", "/users/"+id, map[string]any{"first_name": "Not"}, 403)
		adm.do("POST", "/users/"+id+"/link", map[string]any{}, 403)
		adm.do("DELETE", "/users/"+id, nil, 403)
	}
	tech.do("POST", "/users/"+admID+"/link", map[string]any{}, 403)
	tech.do("DELETE", "/users/"+admID, nil, 403)
	// Nobody does it to themselves.
	for _, c := range []struct {
		who *client
		id  string
	}{{owner, ownerID}, {adm, admID}} {
		c.who.do("POST", "/users/"+c.id+"/link", map[string]any{}, 409)
		c.who.do("DELETE", "/users/"+c.id, nil, 409)
	}
	adm.do("DELETE", "/users/"+techID, nil, 204)
	// Each of these needs a fresh proof.
	hn.advance(11 * time.Minute)
	for _, res := range []response{
		owner.do("DELETE", "/users/"+admID, nil, 403),
		owner.do("POST", "/users/"+admID+"/link", map[string]any{}, 403),
		owner.do("PATCH", "/users/"+admID, map[string]any{"email": "x@example.com"}, 403),
	} {
		if res.code() != "STEP_UP_REQUIRED" {
			t.Fatalf("got %s", res.raw)
		}
	}
}

func TestADeletedPersonIsGone(t *testing.T) {
	w := newWorld(t)
	id := w.connected()
	link := w.owner.do("POST", "/users/"+w.techID+"/link", map[string]any{}, 201)
	w.owner.do("DELETE", "/users/"+w.techID, nil, 204)
	w.ended(id, "REVOKED", "user_changed")
	w.tech.do("GET", "/me", nil, 401)
	w.hn.client().do("POST", "/auth/login", map[string]any{"identifier": "tech", "password": "tech-password-123"}, 401)
	w.hn.client().do("POST", "/auth/reset", map[string]any{"token": link.body["token"], "password": "another-long-password"}, 400)
	if got := names(w.owner); got != "owner" {
		t.Fatalf("users: %s", got)
	}
	for _, res := range []response{
		w.owner.do("PATCH", "/users/"+w.techID, map[string]any{"status": "active"}, 404),
		w.owner.do("POST", "/users/"+w.techID+"/link", map[string]any{}, 404),
		w.owner.do("DELETE", "/users/"+w.techID, nil, 404),
	} {
		if res.code() != "NOT_FOUND" {
			t.Fatalf("got %s", res.raw)
		}
	}
	if got := w.owner.do("GET", "/groups/"+w.group+"/members", nil, 200); strings.Contains(string(got.raw), w.techID) {
		t.Fatalf("still in the group: %s", got.raw)
	}
	w.owner.do("PUT", "/groups/"+w.group+"/members", map[string]any{"items": []any{map[string]any{"user_id": w.techID, "capabilities": []string{"view"}}}}, 400)

	// The history keeps the name, and it is free for somebody else, who gets nothing of the first one.
	if got := w.state(id)["user_name"]; got != "tech" {
		t.Fatalf("the session was by %v", got)
	}
	again, againID := w.hn.member(w.owner, "tech", "technician")
	if againID == w.techID {
		t.Fatal("the same person came back")
	}
	if got := again.do("GET", "/sessions", nil, 200).body["items"].([]any); len(got) != 0 {
		t.Fatalf("sessions of the one before: %v", got)
	}
	w.owner.do("DELETE", "/users/"+againID, nil, 204) // two deleted ones with one name
	if got := w.owner.do("GET", "/audit?event=user.deleted", nil, 200).body["items"].([]any); len(got) != 2 {
		t.Fatalf("audit: %v", got)
	}
}

func TestAnInvitedPersonCanBeDeleted(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	invite := map[string]any{"username": "lena", "role": "viewer", "email": "lena@example.com"}
	first := owner.do("POST", "/users", invite, 201)
	owner.do("DELETE", "/users/"+first.body["user"].(map[string]any)["id"].(string), nil, 204)
	accept(hn, first.body["invitation_token"], 400)
	accept(hn, owner.do("POST", "/users", invite, 201).body["invitation_token"], 204) // the name and the address are free
	if got := names(owner); got != "owner lena" {
		t.Fatalf("users: %s", got)
	}
}

// An admin keeps a link for somebody, who then becomes an owner. The link must not make the admin one.
func TestNoLinkOutlivesARoleOrADisabledAccount(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	adm, _ := hn.admin(owner, "adm")
	_, techID := hn.member(owner, "tech", "technician")
	reset := func(token any) {
		t.Helper()
		hn.client().do("POST", "/auth/reset", map[string]any{"token": token, "password": "another-long-password"}, 400)
	}
	link := adm.do("POST", "/users/"+techID+"/link", map[string]any{}, 201)
	owner.do("PATCH", "/users/"+techID, map[string]any{"role": "owner"}, 200)
	reset(link.body["token"])

	invited := adm.do("POST", "/users", map[string]any{"username": "lena", "role": "viewer"}, 201)
	lena := "/users/" + invited.body["user"].(map[string]any)["id"].(string)
	owner.do("PATCH", lena, map[string]any{"role": "owner"}, 200)
	accept(hn, invited.body["invitation_token"], 400)

	_, monaID := hn.member(owner, "mona", "viewer")
	link = adm.do("POST", "/users/"+monaID+"/link", map[string]any{}, 201)
	adm.do("PATCH", "/users/"+monaID, map[string]any{"status": "disabled"}, 200)
	adm.do("PATCH", "/users/"+monaID, map[string]any{"status": "active"}, 200)
	reset(link.body["token"])
	for event, want := range map[string]int{"user.password_link": 2, "user.invitation_link": 0} {
		got := owner.do("GET", "/audit?event="+event, nil, 200)
		if len(got.body["items"].([]any)) != want || strings.Contains(string(got.raw), link.body["token"].(string)) {
			t.Fatalf("%s: %s", event, got.raw)
		}
	}
}

// People who change each other, and links that are used meanwhile: every request gets an answer that means something.
func TestManagingPeopleAtTheSameTime(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	var admins []*client
	for _, name := range []string{"adm-a", "adm-b"} {
		adm, _ := hn.admin(owner, name)
		admins = append(admins, adm)
	}
	for round := range 8 {
		_, id := hn.member(owner, "tech"+string(rune('a'+round)), "technician")
		link := owner.do("POST", "/users/"+id+"/link", map[string]any{}, 201)
		answers := make(chan int, 4)
		send := func(c *client, method, path string, body any) {
			go func() { answers <- c.send(method, path, body) }()
		}
		send(hn.client(), "POST", "/auth/reset", map[string]any{"token": link.body["token"], "password": "another-long-password"})
		send(admins[0], "DELETE", "/users/"+id, nil)
		send(admins[1], "POST", "/users/"+id+"/link", map[string]any{})
		send(owner, "PATCH", "/users/"+id, map[string]any{"role": "viewer"})
		for range 4 {
			if got := <-answers; got >= 500 {
				t.Fatalf("round %d: status %d", round, got)
			}
		}
		if got := names(owner); strings.Contains(got, "tech") {
			t.Fatalf("not deleted: %s", got)
		}
	}
}

// An admin prepares an account: a password, an address and a passkey of his own. When an owner makes that person an
// owner, nothing of it is left.
func TestAnOwnerStartsFresh(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	adm, _ := hn.admin(owner, "adm")
	tech, techID := hn.member(owner, "tech", "technician")
	path := "/users/" + techID
	adm.do("PATCH", path, map[string]any{"email": "adm@example.com"}, 200)
	hn.passkeyRow(techID)
	promoted := owner.do("PATCH", path, map[string]any{"role": "owner"}, 200)
	if promoted.body["status"] != "invited" || promoted.body["email"] != nil || promoted.body["mfa_enabled"] != false {
		t.Fatalf("promoted %s", promoted.raw)
	}
	tech.do("GET", "/me", nil, 401)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "tech", "password": "tech-password-123"}, 401)
	if n := hn.count(`SELECT count(*) FROM passkeys WHERE user_id=$1`, techID); n != 0 {
		t.Fatalf("%d passkeys are left", n)
	}
	adm.do("POST", path+"/link", map[string]any{}, 403)
	owner.do("PATCH", path, map[string]any{"status": "active"}, 409) // only the invitation makes it active

	// An owner who names the address keeps it, and a disabled person stays disabled.
	accept(hn, owner.do("POST", path+"/link", map[string]any{}, 201).body["token"], 204)
	_, monaID := hn.member(owner, "mona", "viewer")
	owner.do("PATCH", "/users/"+monaID, map[string]any{"status": "disabled"}, 200)
	mona := owner.do("PATCH", "/users/"+monaID, map[string]any{"role": "owner", "email": "mona@example.com"}, 200)
	if mona.body["status"] != "disabled" || mona.body["email"] != "mona@example.com" {
		t.Fatalf("promoted %s", mona.raw)
	}
	if mona = owner.do("PATCH", "/users/"+monaID, map[string]any{"status": "active"}, 200); mona.body["status"] != "invited" {
		t.Fatalf("enabled without a password: %s", mona.raw)
	}
}

func (hn *harness) passkeyRow(userID string) {
	hn.t.Helper()
	if _, err := hn.s.db.Exec(context.Background(), `INSERT INTO passkeys (id, user_id, credential_id, credential, name, created_at) VALUES ($1,$2,$3,'{}','planted',now())`,
		uuid.NewString(), userID, []byte("planted-"+userID)); err != nil {
		hn.t.Fatal(err)
	}
	if n := hn.count(`SELECT count(*) FROM passkeys WHERE user_id=$1`, userID); n != 1 {
		hn.t.Fatal("no passkey to remove")
	}
}

// A request whose body comes late: the person was disabled while it was held back.
func TestABodyThatComesLateIsRefused(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	adm, admID := hn.admin(owner, "adm")
	body, hold := io.Pipe()
	req := httptest.NewRequest("POST", "/api/v1/groups", body)
	req.RemoteAddr = adm.ip + ":40000"
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-CSRF-Token", adm.csrf)
	req.AddCookie(&http.Cookie{Name: cookieName, Value: adm.cookie})
	rec, done := httptest.NewRecorder(), make(chan struct{})
	go func() { defer close(done); hn.h.ServeHTTP(rec, req) }()
	if _, err := hold.Write([]byte("{")); err != nil { // the handler reads: who asks is known by now
		t.Fatal(err)
	}
	owner.do("PATCH", "/users/"+admID, map[string]any{"status": "disabled"}, 200)
	hold.Write([]byte(`"name":"Late","policy_id":"` + uuid.NewString() + `"}`)) //nolint:errcheck
	hold.Close()
	<-done
	if rec.Code != 401 {
		t.Fatalf("status %d: %s", rec.Code, rec.Body)
	}
}
