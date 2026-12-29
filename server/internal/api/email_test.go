package api

import (
	"bufio"
	"bytes"
	"crypto/tls"
	"encoding/base64"
	"encoding/hex"
	"image"
	"image/color"
	"image/png"
	"io"
	"mime/quotedprintable"
	"net"
	"net/http"
	"net/http/httptest"
	"net/mail"
	"regexp"
	"strings"
	"testing"
	"time"
)

// mailServer takes messages like a real one, in one of three ways: "none", "starttls" or "tls".
type mailServer struct {
	port int
	got  chan sentMail
	// lines is all that was said before the connection was encrypted.
	open chan string
}

type sentMail struct{ to, auth, subject, text string }

func startMail(t *testing.T, hn *harness, security string) *mailServer {
	t.Helper()
	made := httptest.NewUnstartedServer(nil)
	made.StartTLS()
	certificate := made.TLS.Certificates[0]
	hn.s.mailRoots = made.Client().Transport.(*http.Transport).TLSClientConfig.RootCAs
	made.Close()
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { listener.Close() }) //nolint:errcheck
	m := &mailServer{port: listener.Addr().(*net.TCPAddr).Port, got: make(chan sentMail, 8), open: make(chan string, 64)}
	secured := &tls.Config{Certificates: []tls.Certificate{certificate}}
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			go m.talk(conn, security, secured)
		}
	}()
	return m
}

func (m *mailServer) talk(conn net.Conn, security string, secured *tls.Config) {
	defer conn.Close()                                 //nolint:errcheck
	conn.SetDeadline(time.Now().Add(10 * time.Second)) //nolint:errcheck
	safe := security == "tls"
	if safe {
		conn = tls.Server(conn, secured)
	}
	r := bufio.NewReader(conn)
	say := func(s string) { io.WriteString(conn, s+"\r\n") } //nolint:errcheck
	say("220 mail")
	var mailed sentMail
	for {
		line, err := r.ReadString('\n')
		if err != nil {
			return
		}
		line = strings.TrimSpace(line)
		if !safe {
			m.open <- line
		}
		switch verb := strings.ToUpper(strings.Fields(line + " x")[0]); {
		case verb == "EHLO":
			say("250-mail")
			if security == "starttls" && !safe {
				say("250-STARTTLS")
			}
			say("250 AUTH PLAIN")
		case verb == "STARTTLS":
			say("220 go")
			conn, safe = tls.Server(conn, secured), true
			r = bufio.NewReader(conn)
		case verb == "AUTH":
			raw, _ := base64.StdEncoding.DecodeString(strings.Fields(line)[2])
			mailed.auth = strings.ReplaceAll(string(raw), "\x00", "|")
			say("235 ok")
		case verb == "RCPT":
			if strings.Contains(line, "refused@") {
				say("550 no such person")
				continue
			}
			mailed.to = regexp.MustCompile(`<(.*)>`).FindStringSubmatch(line)[1]
			say("250 ok")
		case verb == "DATA":
			say("354 go")
			var data strings.Builder
			for {
				part, err := r.ReadString('\n')
				if err != nil {
					return
				}
				if part == ".\r\n" {
					break
				}
				data.WriteString(part)
			}
			message, err := mail.ReadMessage(strings.NewReader(data.String()))
			if err != nil {
				return
			}
			text, _ := io.ReadAll(quotedprintable.NewReader(message.Body))
			mailed.subject, mailed.text = message.Header.Get("Subject"), string(text)
			m.got <- mailed
			say("250 ok")
		case verb == "QUIT":
			say("221 bye")
			return
		default:
			say("250 ok")
		}
	}
}

func (m *mailServer) next(t *testing.T) sentMail {
	t.Helper()
	select {
	case got := <-m.got:
		return got
	case <-time.After(10 * time.Second):
		t.Fatal("no email came")
		return sentMail{}
	}
}

func saveEmail(c *client, revision string, change map[string]any, want int) response {
	body := map[string]any{"host": "127.0.0.1", "port": 1, "security": "starttls", "username": "me", "from": "Remvanta <remvanta@example.com>", "address": "https://remote.example.com"}
	for k, v := range change {
		body[k] = v
	}
	c.header = map[string]string{"If-Match": revision}
	defer func() { c.header = nil }()
	return c.do("PUT", "/settings/email", body, want)
}

func TestEmailGoesOutEncryptedAndThePasswordStays(t *testing.T) {
	for _, security := range []string{"tls", "starttls"} {
		t.Run(security, func(t *testing.T) {
			hn := newHarness(t)
			owner, _, _ := hn.owner()
			post := startMail(t, hn, security)
			// Without a mail server nothing pretends to send.
			owner.do("POST", "/settings/email/test", nil, 409)
			hn.client().do("POST", "/auth/forgot", map[string]any{"identifier": "owner"}, 409)

			saved := saveEmail(owner, "1", map[string]any{"port": post.port, "security": security, "password": "s3cret"}, 200)
			if saved.body["password_set"] != true || bytes.Contains(saved.raw, []byte("s3cret")) || bytes.Contains(saved.raw, []byte("sealed")) {
				t.Fatalf("saved %s", saved.raw)
			}
			if all := owner.do("GET", "/settings", nil, 200); bytes.Contains(all.raw, []byte("s3cret")) || bytes.Contains(all.raw, []byte("sealed")) {
				t.Fatalf("settings %s", all.raw)
			}
			var stored string
			if err := hn.s.db.QueryRow(t.Context(), `SELECT value::text FROM settings WHERE section='email'`).Scan(&stored); err != nil || strings.Contains(stored, "s3cret") {
				t.Fatalf("stored %s %v", stored, err)
			}

			owner.do("POST", "/settings/email/test", nil, 409) // this account has no address
			owner.do("PATCH", "/account", map[string]any{"email": "me@example.com"}, 200)
			owner.do("POST", "/settings/email/test", nil, 200)
			if got := post.next(t); got.to != "me@example.com" || got.auth != "|me|s3cret" || !strings.Contains(got.text, "https://remote.example.com") {
				t.Fatalf("mail %+v", got)
			}
			for len(post.open) > 0 {
				if line := <-post.open; strings.HasPrefix(line, "AUTH") || strings.HasPrefix(line, "MAIL") {
					t.Fatalf("said in the open: %s", line)
				}
			}
			owner.do("PATCH", "/account", map[string]any{"email": "refused@example.com"}, 200)
			failed := owner.do("POST", "/settings/email/test", nil, 502)
			if !bytes.Contains(failed.raw, []byte("no such person")) {
				t.Fatalf("why %s", failed.raw)
			}
		})
	}
}

func TestEmailSettingsAreChecked(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	for field, value := range map[string]any{"host": "a b", "port": 70000, "security": "maybe", "from": "nobody", "address": "remote.example.com/x", "username": "a\r\nb", "password": "a\nb"} {
		res := saveEmail(owner, "1", map[string]any{field: value}, 400)
		if fields, _ := res.body["error"].(map[string]any)["fields"].(map[string]any); fields[field] == nil {
			t.Fatalf("%s: %s", field, res.raw)
		}
	}
	saveEmail(owner, "1", map[string]any{"security": "none", "password": "x"}, 400)
	saveEmail(owner, "1", map[string]any{"password": "x"}, 200)
	// The stored password goes to no other server than the one it was typed for.
	saveEmail(owner, "2", map[string]any{"host": "evil.example.com"}, 400)
	saveEmail(owner, "2", map[string]any{"from": "other@example.com"}, 200)
	// Off: nothing of it stays.
	if off := saveEmail(owner, "3", map[string]any{"host": ""}, 200); off.body["password_set"] != false || off.body["username"] != "" {
		t.Fatalf("off %s", off.raw)
	}
	// It is off. What is typed without a mail server is not thrown away without a word.
	for _, typed := range []map[string]any{{"host": ""}, {"host": "", "username": "", "from": "a@example.com"}, {"host": "", "username": "", "from": "", "password": "x"}} {
		if wrong := saveEmail(owner, "4", typed, 400); !bytes.Contains(wrong.raw, []byte("Type the name of your mail server too.")) {
			t.Fatalf("no mail server: %s", wrong.raw)
		}
	}
	tech, _ := hn.member(owner, "tess", "technician")
	saveEmail(tech, "4", nil, 403)
	tech.do("POST", "/settings/email/test", nil, 403)
	// Nor an admin: links that make somebody an owner go through this server.
	admin, _ := hn.member(owner, "adam", "admin")
	saveEmail(admin, "4", nil, 403)
	admin.do("POST", "/settings/email/test", nil, 403)

	// A server that lost its encryption gets nothing.
	bare := startMail(t, hn, "none")
	saveEmail(owner, "4", map[string]any{"port": bare.port, "password": "x"}, 200)
	owner.do("PATCH", "/account", map[string]any{"email": "me@example.com"}, 200)
	if res := owner.do("POST", "/settings/email/test", nil, 502); !bytes.Contains(res.raw, []byte("STARTTLS")) {
		t.Fatalf("why %s", res.raw)
	}
}

func TestAForgottenPasswordIsReplacedByEmail(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	post := startMail(t, hn, "tls")
	saveEmail(owner, "1", map[string]any{"port": post.port, "security": "tls", "password": "x"}, 200)
	invited := owner.do("POST", "/users", map[string]any{"username": "mona", "role": "technician", "email": "mona@example.com", "first_name": " Mona ", "last_name": "Al  Ali"}, 201)
	if user := invited.body["user"].(map[string]any); user["display_name"] != "Mona Al Ali" || user["last_name"] != "Al Ali" || invited.body["emailed"] != true {
		t.Fatalf("invited %s", invited.raw)
	}
	if got := post.next(t); !strings.Contains(got.text, "https://remote.example.com/invite#"+invited.body["invitation_token"].(string)) || !strings.HasPrefix(got.text, "Hello Mona,") {
		t.Fatalf("invitation %+v", got)
	}
	owner.do("PATCH", "/account", map[string]any{"email": "me@example.com"}, 200)

	// Nobody by that name, and somebody who has not accepted yet: the same answer, and no email.
	someone := hn.client()
	someone.do("POST", "/auth/forgot", map[string]any{"identifier": "nobody"}, 204)
	someone.do("POST", "/auth/forgot", map[string]any{"identifier": "mona"}, 204)
	// The name of the server in the link is the one that was set, whatever the request says.
	someone.do("POST", "/auth/forgot", map[string]any{"identifier": "ME@example.com"}, 204)
	got := post.next(t)
	found := regexp.MustCompile(`https://remote\.example\.com/new-password#(\S+)`).FindStringSubmatch(got.text)
	if got.to != "me@example.com" || found == nil {
		t.Fatalf("mail %+v", got)
	}
	// Asked again at once: no second email.
	someone.do("POST", "/auth/forgot", map[string]any{"identifier": "owner"}, 204)
	select {
	case more := <-post.got:
		t.Fatalf("one too many: %+v", more)
	case <-time.After(300 * time.Millisecond):
	}

	someone.do("POST", "/auth/reset", map[string]any{"token": strings.Repeat("x", 43), "password": "a new password 1"}, 400)
	someone.do("POST", "/auth/reset", map[string]any{"token": found[1], "password": "short"}, 400)
	owner.do("GET", "/me", nil, 200)
	someone.do("POST", "/auth/reset", map[string]any{"token": found[1], "password": "a new password 1"}, 204)
	owner.do("GET", "/me", nil, 401) // signed out everywhere
	someone.do("POST", "/auth/reset", map[string]any{"token": found[1], "password": "a new password 2"}, 400)

	// The second step still stands between the email and the account.
	back := hn.client()
	back.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 401)
	if state := back.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": "a new password 1"}, 200); state.body["status"] != "mfa_required" {
		t.Fatalf("state %s", state.raw)
	}
	hn.advance(31 * time.Second)
	back.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)

	// A stranger who asks again and again ends no link that is open, and sends no more than a few.
	hn.advance(passwordResetTTL + time.Second)
	var open []string
	for range passwordResetMost + 2 {
		hn.client().do("POST", "/auth/forgot", map[string]any{"identifier": "owner"}, 204)
		select {
		case got := <-post.got:
			open = append(open, regexp.MustCompile(`new-password#(\S+)`).FindStringSubmatch(got.text)[1])
		case <-time.After(500 * time.Millisecond):
		}
		hn.advance(passwordResetEvery + time.Second)
	}
	if len(open) != passwordResetMost {
		t.Fatalf("%d links are open", len(open))
	}
	hn.client().do("POST", "/auth/reset", map[string]any{"token": open[0], "password": "a new password 1"}, 204)
	hn.client().do("POST", "/auth/reset", map[string]any{"token": open[1], "password": "a new password 2"}, 400)
	back = hn.client()
	back.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": "a new password 1"}, 200)
	hn.advance(31 * time.Second)
	back.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)

	// Too old, or the address was changed since: worth nothing.
	for _, spoil := range []func(){
		func() { hn.advance(passwordResetTTL + time.Second) },
		func() {
			hn.stepUp(back, secret)
			back.do("PATCH", "/account", map[string]any{"email": "other@example.com"}, 200)
		},
	} {
		hn.advance(passwordResetEvery + time.Second)
		hn.client().do("POST", "/auth/forgot", map[string]any{"identifier": "owner"}, 204)
		token := regexp.MustCompile(`new-password#(\S+)`).FindStringSubmatch(post.next(t).text)[1]
		spoil()
		hn.client().do("POST", "/auth/reset", map[string]any{"token": token, "password": "a new password 3"}, 400)
	}
}

func TestPeopleHaveANameAnAddressAndAPicture(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	me := owner.do("PATCH", "/account", map[string]any{"first_name": "Fahed", "last_name": "Alhammadi"}, 200).body
	if me["display_name"] != "Fahed Alhammadi" || me["picture"] != nil {
		t.Fatalf("me %v", me)
	}
	if n := len(owner.do("GET", "/audit?event=account.name_changed", nil, 200).body["items"].([]any)); n != 1 {
		t.Fatalf("%d lines about the name", n)
	}
	if me = owner.do("PATCH", "/account", map[string]any{"last_name": ""}, 200).body; me["display_name"] != "Fahed" {
		t.Fatalf("me %v", me)
	}
	owner.do("PATCH", "/account", map[string]any{"first_name": "a\u202eb"}, 400)
	owner.do("PATCH", "/account", map[string]any{"first_name": "a\u061cb"}, 400)
	owner.do("PATCH", "/account", map[string]any{"first_name": strings.Repeat("x", 65)}, 400)
	tech, _ := hn.member(owner, "tess", "technician")
	// A new address is where a link for a new password goes: it needs a fresh proof. A name does not.
	hn.advance(20 * time.Minute)
	owner.do("PATCH", "/account", map[string]any{"first_name": "F", "email": ""}, 200) // it had none
	owner.do("PATCH", "/account", map[string]any{"email": "me@example.com"}, 403)
	hn.stepUp(owner, secret)
	owner.do("PATCH", "/account", map[string]any{"email": "nonsense"}, 400)
	owner.do("PATCH", "/account", map[string]any{"email": "me@example.com"}, 200)
	id := owner.do("GET", "/me", nil, 200).body["user"].(map[string]any)["id"].(string)

	send := func(c *client, kind string, data []byte, want int) {
		t.Helper()
		req := httptest.NewRequest("PUT", "/api/v1/account/picture", bytes.NewReader(data))
		req.AddCookie(&http.Cookie{Name: cookieName, Value: c.cookie})
		req.Header.Set("Content-Type", kind)
		req.Header.Set("X-CSRF-Token", c.csrf)
		rec := httptest.NewRecorder()
		hn.h.ServeHTTP(rec, req)
		if rec.Code != want {
			t.Fatalf("picture: %d, want %d: %s", rec.Code, want, rec.Body)
		}
	}
	draw := func(side int) []byte {
		picture := image.NewPaletted(image.Rect(0, 0, side, side), color.Palette{color.White, color.Black})
		var out bytes.Buffer
		if err := png.Encode(&out, picture); err != nil {
			t.Fatal(err)
		}
		return out.Bytes()
	}
	tech.do("GET", "/users/"+id+"/picture", nil, 404)
	// What follows the picture in the file is not kept: only what was drawn is.
	send(owner, "image/png", append(draw(64), "<script>alert(1)</script>"...), 204)
	seen := tech.do("GET", "/users/"+id+"/picture", nil, 200)
	if seen.header.Get("Content-Type") != "image/png" || bytes.Contains(seen.raw, []byte("script")) {
		t.Fatalf("picture %v", seen.header)
	}
	if _, err := png.Decode(bytes.NewReader(seen.raw)); err != nil {
		t.Fatal(err)
	}
	hn.client().do("GET", "/users/"+id+"/picture", nil, 401)
	if picture := owner.do("GET", "/me", nil, 200).body["user"].(map[string]any)["picture"]; picture == nil {
		t.Fatal("the page is not told that there is a picture")
	}
	// The page sends it inside JSON.
	owner.do("PUT", "/account/picture", map[string]any{"picture_hex": hex.EncodeToString(draw(32))}, 204)
	if picture, err := png.Decode(bytes.NewReader(tech.do("GET", "/users/"+id+"/picture", nil, 200).raw)); err != nil || picture.Bounds().Dx() != 32 {
		t.Fatalf("the picture inside JSON: %v", err)
	}
	owner.do("PUT", "/account/picture", map[string]any{"picture_hex": "not digits"}, 400)
	owner.do("PUT", "/account/picture", map[string]any{}, 400)
	owner.do("PUT", "/account/picture", map[string]any{"picture_hex": strings.Repeat("00", maxPictureBytes+200)}, 413)
	send(owner, "image/png", draw(maxPictureSide+1), 400)
	send(owner, "image/svg+xml", []byte("<svg/>"), 400)
	send(owner, "image/png", make([]byte, maxPictureBytes+1), 413)
	owner.do("DELETE", "/account/picture", nil, 204)
	owner.do("GET", "/users/"+id+"/picture", nil, 404)
}
