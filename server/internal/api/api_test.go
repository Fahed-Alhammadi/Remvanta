package api

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"encoding/csv"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"sort"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/getkin/kin-openapi/openapi3"
	"github.com/getkin/kin-openapi/openapi3filter"
	"github.com/getkin/kin-openapi/routers"
	"github.com/getkin/kin-openapi/routers/gorillamux"
	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// These tests need a real PostgreSQL. Set REMVANTA_TEST_DATABASE_URL to an empty database
// the tests may wipe. Without it they are skipped, and CI fails if they are skipped.

const ownerPassword = "owner-password-for-tests"

type harness struct {
	t      *testing.T
	s      *Server
	h      http.Handler
	router routers.Router
	mu     sync.Mutex
	now    time.Time
}

// The clock is a fake one, so tests can move time. Signaling goroutines read it too.
func (hn *harness) clock() time.Time {
	hn.mu.Lock()
	defer hn.mu.Unlock()
	return hn.now
}

func (hn *harness) advance(d time.Duration) {
	hn.mu.Lock()
	hn.now = hn.now.Add(d)
	hn.mu.Unlock()
}

var contract = func() *openapi3.T {
	loader := openapi3.NewLoader()
	doc, err := loader.LoadFromFile("../../../contracts/openapi.yaml")
	if err != nil {
		panic(err)
	}
	if err := doc.Validate(loader.Context); err != nil {
		panic("contracts/openapi.yaml is not valid: " + err.Error())
	}
	return doc
}()

func newHarness(t *testing.T) *harness {
	t.Helper()
	return startHarness(t, emptyDatabase(t))
}

// emptyDatabase wipes the test database and gives the configuration of a server on it.
func emptyDatabase(t *testing.T) Config {
	t.Helper()
	url := os.Getenv("REMVANTA_TEST_DATABASE_URL")
	if url == "" {
		if os.Getenv("CI") != "" {
			t.Fatal("REMVANTA_TEST_DATABASE_URL is not set in CI")
		}
		t.Skip("REMVANTA_TEST_DATABASE_URL is not set")
	}
	ctx := context.Background()
	conn, err := pgx.Connect(ctx, url)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := conn.Exec(ctx, "DROP SCHEMA public CASCADE; CREATE SCHEMA public"); err != nil {
		t.Fatal(err)
	}
	conn.Close(ctx)
	return Config{DatabaseURL: url, DataDir: t.TempDir(), Organization: "Test Org", AdminUsername: "owner", AdminPassword: ownerPassword,
		PasswordParams: secure.PasswordParams{MemoryKiB: 64, Time: 1, Threads: 1}}
}

// startHarness starts a server on the database as it is.
func startHarness(t *testing.T, cfg Config) *harness {
	t.Helper()
	var logs io.Writer = io.Discard
	if os.Getenv("REMVANTA_TEST_LOG") != "" {
		logs = os.Stderr
	}
	s, err := New(context.Background(), cfg, slog.New(slog.NewTextHandler(logs, nil)))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(s.Close)
	hn := &harness{t: t, s: s, h: s.Handler(), now: time.Now().UTC().Truncate(time.Second)}
	s.now = hn.clock
	if hn.router, err = gorillamux.NewRouter(contract); err != nil {
		t.Fatal(err)
	}
	return hn
}

// client is one browser or one device.
type client struct {
	hn     *harness
	cookie string
	csrf   string
	bearer string
	ip     string
	header map[string]string
}

func (hn *harness) client() *client { return &client{hn: hn, ip: "198.51.100.7"} }

type response struct {
	status int
	header http.Header
	raw    []byte
	body   map[string]any
}

func (r response) code() string {
	if e, ok := r.body["error"].(map[string]any); ok {
		return e["code"].(string)
	}
	return ""
}

// do sends a request and checks the response against the contract. Requests the test
// expects to succeed (want < 400) are checked against the contract too.
func (c *client) do(method, path string, body any, want int) response {
	t := c.hn.t
	t.Helper()
	var payload []byte
	if body != nil {
		payload, _ = json.Marshal(body)
	}
	req := httptest.NewRequest(method, "/api/v1"+path, bytes.NewReader(payload))
	req.RemoteAddr = c.ip + ":40000"
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if c.cookie != "" {
		req.AddCookie(&http.Cookie{Name: cookieName, Value: c.cookie})
	}
	if c.csrf != "" {
		req.Header.Set("X-CSRF-Token", c.csrf)
	}
	if c.bearer != "" {
		req.Header.Set("Authorization", "Bearer "+c.bearer)
	}
	for k, v := range c.header {
		req.Header.Set(k, v)
	}
	rec := httptest.NewRecorder()
	c.hn.h.ServeHTTP(rec, req)
	res := response{status: rec.Code, header: rec.Header(), raw: rec.Body.Bytes()}
	if strings.HasPrefix(rec.Header().Get("Content-Type"), "application/json") {
		if err := json.Unmarshal(res.raw, &res.body); err != nil {
			t.Fatalf("%s %s: response is not a JSON object: %s", method, path, res.raw)
		}
	}
	if res.status != want {
		t.Fatalf("%s %s: status %d, want %d: %s", method, path, res.status, want, res.raw)
	}
	for _, sc := range rec.Result().Cookies() {
		if sc.Name == cookieName {
			if !sc.HttpOnly || sc.SameSite != http.SameSiteLaxMode || sc.Path != "/" {
				t.Fatalf("session cookie has weak attributes: %+v", sc)
			}
			c.cookie = sc.Value
		}
	}
	if token, ok := res.body["csrf_token"].(string); ok {
		c.csrf = token
	}

	// Contract check.
	route, params, err := c.hn.router.FindRoute(req)
	if err != nil {
		t.Fatalf("%s %s is not in the contract: %v", method, path, err)
	}
	opts := &openapi3filter.Options{AuthenticationFunc: openapi3filter.NoopAuthenticationFunc, IncludeResponseStatus: true, MultiError: true}
	reqInput := &openapi3filter.RequestValidationInput{Request: req, PathParams: params, Route: route, Options: opts}
	if want < 400 {
		req.Body = io.NopCloser(bytes.NewReader(payload))
		if err := openapi3filter.ValidateRequest(context.Background(), reqInput); err != nil {
			t.Fatalf("%s %s: the request does not match the contract: %v", method, path, err)
		}
	}
	if err := openapi3filter.ValidateResponse(context.Background(), &openapi3filter.ResponseValidationInput{
		RequestValidationInput: reqInput, Status: res.status, Header: res.header, Body: io.NopCloser(bytes.NewReader(res.raw)), Options: opts}); err != nil {
		t.Fatalf("%s %s: the %d response does not match the contract: %v\n%s", method, path, res.status, err, res.raw)
	}
	return res
}

func (hn *harness) totp(secret string) string {
	code, err := secure.TOTPCode(secret, hn.clock())
	if err != nil {
		hn.t.Fatal(err)
	}
	return code
}

// owner signs in as the bootstrap owner and completes the forced two-step setup.
func (hn *harness) owner() (*client, string, []string) {
	hn.t.Helper()
	c := hn.client()
	res := c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	if res.body["status"] != "mfa_setup_required" {
		hn.t.Fatalf("a new owner must be forced to set up two-step sign-in, got %v", res.body["status"])
	}
	secret := c.do("POST", "/account/totp/setup", nil, 200).body["secret"].(string)
	res = c.do("POST", "/account/totp/confirm", map[string]any{"code": hn.totp(secret)}, 200)
	var codes []string
	for _, v := range res.body["recovery_codes"].([]any) {
		codes = append(codes, v.(string))
	}
	hn.advance(31 * time.Second) // the next sign-in needs a fresh code
	return c, secret, codes
}

// stepUp proves the owner's identity again with a fresh code.
func (hn *harness) stepUp(c *client, secret string) {
	hn.t.Helper()
	hn.advance(31 * time.Second)
	c.do("POST", "/auth/step-up", map[string]any{"code": hn.totp(secret)}, 200)
}

// member invites a user, accepts the invitation and signs in.
func (hn *harness) member(admin *client, name, role string) (*client, string) {
	hn.t.Helper()
	res := admin.do("POST", "/users", map[string]any{"username": name, "role": role}, 201)
	token := res.body["invitation_token"].(string)
	id := res.body["user"].(map[string]any)["id"].(string)
	hn.client().do("POST", "/invitations/accept", map[string]any{"token": token, "password": name + "-password-123"}, 204)
	c := hn.client()
	c.do("POST", "/auth/login", map[string]any{"identifier": name, "password": name + "-password-123"}, 200)
	return c, id
}

// withTOTP sets up two-step sign-in for a member and gives a fresh proof.
func (hn *harness) withTOTP(c *client) string {
	hn.t.Helper()
	secret := c.do("POST", "/account/totp/setup", nil, 200).body["secret"].(string)
	c.do("POST", "/account/totp/confirm", map[string]any{"code": hn.totp(secret)}, 200)
	hn.stepUp(c, secret)
	return secret
}

type testDevice struct {
	key *ecdsa.PrivateKey
	pub []byte
	id  string
}

func (hn *harness) sign(key *ecdsa.PrivateKey, message []byte) string {
	digest := sha256.Sum256(message)
	r, s, err := ecdsa.Sign(rand.Reader, key, digest[:])
	if err != nil {
		hn.t.Fatal(err)
	}
	sig := make([]byte, 64)
	r.FillBytes(sig[:32])
	s.FillBytes(sig[32:])
	return secure.Encode(sig)
}

func newKey(t *testing.T) (*ecdsa.PrivateKey, []byte) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := key.PublicKey.Bytes()
	return key, raw
}

func (hn *harness) challenge() (string, []byte) {
	res := hn.client().do("POST", "/agent/challenge", nil, 201)
	nonce, _ := secure.Decode(res.body["nonce"].(string))
	return res.body["challenge_id"].(string), nonce
}

func (hn *harness) enrollBody(d *testDevice, code string, signCode string) map[string]any {
	id, nonce := hn.challenge()
	return map[string]any{"challenge_id": id, "enrollment_code": code, "name": "Mac mini", "platform": "macos", "os_version": "27.2",
		"agent_version": "0.1.0", "public_key": secure.Encode(d.pub), "key_protection": "hardware",
		"proof": hn.sign(d.key, secure.EnrollMessage(signCode, nonce, d.pub))}
}

func (hn *harness) defaultGroup(admin *client) string {
	return admin.do("GET", "/groups", nil, 200).body["items"].([]any)[0].(map[string]any)["id"].(string)
}

// enroll creates a code for the group and enrolls a new device with it.
func (hn *harness) enroll(admin *client, group string) *testDevice {
	hn.t.Helper()
	code := admin.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
	d := &testDevice{}
	d.key, d.pub = newKey(hn.t)
	res := hn.client().do("POST", "/agent/enroll", hn.enrollBody(d, code, code), 201)
	d.id = res.body["device"].(map[string]any)["id"].(string)
	return d
}

func (hn *harness) deviceToken(d *testDevice) string {
	id, nonce := hn.challenge()
	res := hn.client().do("POST", "/agent/auth", map[string]any{"challenge_id": id, "device_id": d.id,
		"signature": hn.sign(d.key, secure.DeviceAuthMessage(uuid.MustParse(d.id), nonce))}, 200)
	return res.body["token"].(string)
}

var heartbeat = map[string]any{"agent_version": "0.1.0", "os_version": "27.2", "capabilities": []string{"view", "control"},
	"unattended_enabled": false, "readiness": map[string]any{"screen": "granted", "control": "granted", "audio": "unknown"}}

// ---------------------------------------------------------------- the tests

func TestRoutesMatchContract(t *testing.T) {
	var inContract []string
	for path, item := range contract.Paths.Map() {
		for method := range item.Operations() {
			inContract = append(inContract, method+" "+path)
		}
	}
	implemented := Routes()
	sort.Strings(inContract)
	sort.Strings(implemented)
	if strings.Join(inContract, "\n") != strings.Join(implemented, "\n") {
		t.Fatalf("contract and server disagree.\ncontract:\n%s\n\nserver:\n%s", strings.Join(inContract, "\n"), strings.Join(implemented, "\n"))
	}
}

func TestOwnerSignInAndTwoStep(t *testing.T) {
	hn := newHarness(t)
	info := hn.client().do("GET", "/server/info", nil, 200)
	if info.body["setup_complete"] != true || info.body["organization"] != "Test Org" {
		t.Fatalf("server info: %v", info.body)
	}

	// Before two-step setup the owner can do nothing else.
	c := hn.client()
	c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	if got := c.do("GET", "/users", nil, 403).code(); got != "MFA_SETUP_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	secret := c.do("POST", "/account/totp/setup", nil, 200).body["secret"].(string)
	c.do("POST", "/account/totp/confirm", map[string]any{"code": "000000"}, 400)
	c.do("POST", "/account/totp/confirm", map[string]any{"code": hn.totp(secret)}, 200)
	c.do("GET", "/users", nil, 200)
	if me := c.do("GET", "/me", nil, 200); me.body["status"] != "authenticated" {
		t.Fatalf("me: %v", me.body)
	}

	// The next sign-in stops at the second step, and the code just used does not work again.
	c2 := hn.client()
	res := c2.do("POST", "/auth/login", map[string]any{"identifier": "OWNER", "password": ownerPassword}, 200)
	if res.body["status"] != "mfa_required" || res.body["user"] != nil {
		t.Fatalf("expected mfa_required with no user details, got %v", res.body)
	}
	if got := c2.do("GET", "/users", nil, 403).code(); got != "MFA_REQUIRED" {
		t.Fatalf("got %s", got)
	}
	if got := c2.do("POST", "/account/totp/setup", nil, 403).code(); got != "MFA_REQUIRED" {
		t.Fatalf("a half signed-in session could replace the TOTP secret: %s", got)
	}
	c2.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 401) // replay of the setup code
	hn.advance(31 * time.Second)
	c2.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 200)
	c2.do("GET", "/users", nil, 200)

	// Logout ends the session on the server, not just in the browser.
	old := c2.cookie
	c2.do("POST", "/auth/logout", nil, 204)
	c2.cookie = old
	c2.do("GET", "/me", nil, 401)
}

func TestRecoveryCodeWorksOnce(t *testing.T) {
	hn := newHarness(t)
	_, _, codes := hn.owner()
	for i, want := range []int{200, 401} {
		c := hn.client()
		c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
		c.do("POST", "/auth/mfa", map[string]any{"recovery_code": strings.ToLower(codes[0])}, want)
		_ = i
	}
}

func TestFiveWrongCodesEndTheAttempt(t *testing.T) {
	hn := newHarness(t)
	_, secret, _ := hn.owner()
	c := hn.client()
	c.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
	for range 5 {
		c.do("POST", "/auth/mfa", map[string]any{"code": "000000"}, 401)
	}
	if got := c.do("POST", "/auth/mfa", map[string]any{"code": hn.totp(secret)}, 401).code(); got != "UNAUTHENTICATED" {
		t.Fatalf("the right code was accepted after five wrong ones: %s", got)
	}
}

func TestLoginFailuresLookAlikeAndAreLimited(t *testing.T) {
	hn := newHarness(t)
	a := hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": "wrong-password-1"}, 401)
	elsewhere := hn.client()
	elsewhere.ip = "198.51.100.50"
	b := elsewhere.do("POST", "/auth/login", map[string]any{"identifier": "nobody", "password": "wrong-password-1"}, 401)
	if a.code() != b.code() || a.body["error"].(map[string]any)["message"] != b.body["error"].(map[string]any)["message"] {
		t.Fatal("a wrong password and an unknown user give different answers")
	}
	for range hn.s.set().Security.SignInAttempts - 1 {
		hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": "wrong-password-1"}, 401)
	}
	res := hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 429)
	if res.header.Get("Retry-After") == "" {
		t.Fatal("no Retry-After on a rate-limited sign-in")
	}
	// The limit is per address and per account: another address is still blocked for this account.
	other := hn.client()
	other.ip = "198.51.100.99"
	other.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 429)
	hn.advance(15*time.Minute + time.Second)
	other.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
}

func TestCSRFAndOrigin(t *testing.T) {
	hn := newHarness(t)
	c, _, _ := hn.owner()
	token := c.csrf
	c.csrf = ""
	if got := c.do("POST", "/policies", map[string]any{}, 403).code(); got != "CSRF" {
		t.Fatalf("a request without the CSRF token got %s", got)
	}
	c.csrf = "wrong"
	c.do("POST", "/auth/logout", nil, 403)
	c.csrf = token
	c.header = map[string]string{"Origin": "https://evil.example"}
	if got := c.do("POST", "/auth/logout", nil, 403).code(); got != "CSRF" {
		t.Fatalf("a cross-site request got %s", got)
	}
	// Sign-in itself refuses a cross-site request too.
	x := hn.client()
	x.header = map[string]string{"Origin": "https://evil.example"}
	x.do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 403)
	c.header = map[string]string{"Origin": "http://example.com"} // httptest's own host
	c.do("POST", "/auth/logout", nil, 204)
}

func TestSecureCookieFollowsTheConnection(t *testing.T) {
	hn := newHarness(t)
	for proto, want := range map[string]bool{"": false, "https": true} {
		req := httptest.NewRequest("POST", "/api/v1/auth/login", strings.NewReader(`{"identifier":"owner","password":"`+ownerPassword+`"}`))
		if proto != "" {
			req.Header.Set("X-Forwarded-Proto", proto)
		}
		rec := httptest.NewRecorder()
		hn.h.ServeHTTP(rec, req)
		cookies := rec.Result().Cookies()
		if len(cookies) != 1 || cookies[0].Secure != want {
			t.Fatalf("proto %q: Secure=%v, want %v", proto, cookies, want)
		}
	}
}

func TestSessionExpires(t *testing.T) {
	hn := newHarness(t)
	c, _, _ := hn.owner()
	hn.advance(hn.s.set().sessionIdle() - time.Hour)
	c.do("GET", "/me", nil, 200) // activity slides the idle timeout
	hn.advance(hn.s.set().sessionIdle() - time.Hour)
	c.do("GET", "/me", nil, 200)
	hn.advance(hn.s.set().sessionIdle() + time.Minute)
	c.do("GET", "/me", nil, 401)
}

func TestUsersAndRoles(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	ownerID := owner.do("GET", "/me", nil, 200).body["user"].(map[string]any)["id"].(string)

	// Validation and duplicates.
	owner.do("POST", "/users", map[string]any{"username": "Bad Name", "role": "viewer"}, 400)
	owner.do("POST", "/users", map[string]any{"username": "tech", "role": "root"}, 400)
	tech, techID := hn.member(owner, "tech", "technician")
	if got := owner.do("POST", "/users", map[string]any{"username": "tech", "role": "viewer"}, 409).code(); got != "ALREADY_EXISTS" {
		t.Fatalf("got %s", got)
	}

	// A technician cannot manage anything.
	for _, path := range []string{"/users", "/groups", "/policies", "/audit"} {
		if got := tech.do("GET", path, nil, 403).code(); got != "ACCESS_DENIED" {
			t.Fatalf("technician on %s: %s", path, got)
		}
	}
	tech.do("POST", "/enrollments", map[string]any{"group_id": uuid.NewString()}, 403)
	tech.do("PATCH", "/users/"+techID, map[string]any{"role": "owner"}, 403)

	// An invitation works once and not after it expires.
	res := owner.do("POST", "/users", map[string]any{"username": "late", "role": "viewer", "email": "late@example.com"}, 201)
	token := res.body["invitation_token"].(string)
	hn.client().do("POST", "/invitations/accept", map[string]any{"token": token, "password": "short"}, 400)
	hn.advance(invitationTTL + time.Minute)
	hn.client().do("POST", "/invitations/accept", map[string]any{"token": token, "password": "long-enough-password"}, 400)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "late@example.com", "password": "long-enough-password"}, 401)

	// An admin must set up two-step sign-in, and cannot touch owners.
	hn.advance(-invitationTTL)
	res = owner.do("POST", "/users", map[string]any{"username": "adm", "role": "admin"}, 201)
	hn.client().do("POST", "/invitations/accept", map[string]any{"token": res.body["invitation_token"], "password": "adm-password-12345"}, 204)
	hn.client().do("POST", "/invitations/accept", map[string]any{"token": res.body["invitation_token"], "password": "adm-password-99999"}, 400)
	adm := hn.client()
	if st := adm.do("POST", "/auth/login", map[string]any{"identifier": "adm", "password": "adm-password-12345"}, 200).body["status"]; st != "mfa_setup_required" {
		t.Fatalf("admin sign-in status %v", st)
	}
	secret := adm.do("POST", "/account/totp/setup", nil, 200).body["secret"].(string)
	adm.do("POST", "/account/totp/confirm", map[string]any{"code": hn.totp(secret)}, 200)
	adm.do("POST", "/users", map[string]any{"username": "owner2", "role": "owner"}, 403)
	adm.do("PATCH", "/users/"+ownerID, map[string]any{"status": "disabled"}, 403)
	adm.do("PATCH", "/users/"+ownerID, map[string]any{"role": "viewer"}, 403)
	adm.do("PATCH", "/users/"+techID, map[string]any{"role": "owner"}, 403)

	// The last owner cannot be demoted or disabled, even by themselves.
	if got := owner.do("PATCH", "/users/"+ownerID, map[string]any{"role": "admin"}, 409).code(); got != "LAST_OWNER" {
		t.Fatalf("got %s", got)
	}
	owner.do("PATCH", "/users/"+ownerID, map[string]any{"status": "disabled"}, 409)

	// Disabling a user ends their session at once; a role change does too.
	tech.do("GET", "/me", nil, 200)
	owner.do("PATCH", "/users/"+techID, map[string]any{"role": "viewer"}, 200)
	tech.do("GET", "/me", nil, 401)
	tech.do("POST", "/auth/login", map[string]any{"identifier": "tech", "password": "tech-password-123"}, 200)
	owner.do("PATCH", "/users/"+techID, map[string]any{"status": "disabled"}, 200)
	tech.do("GET", "/me", nil, 401)
	tech.do("POST", "/auth/login", map[string]any{"identifier": "tech", "password": "tech-password-123"}, 401)

	// Password change: needs the current one, ends other sessions.
	second := hn.client()
	second.do("POST", "/auth/login", map[string]any{"identifier": "adm", "password": "adm-password-12345"}, 200)
	adm.do("POST", "/account/password", map[string]any{"current_password": "wrong", "new_password": "a-new-long-password"}, 400)
	adm.do("POST", "/account/password", map[string]any{"current_password": "adm-password-12345", "new_password": "a-new-long-password"}, 204)
	adm.do("GET", "/me", nil, 200)
	second.do("GET", "/me", nil, 401)

	// Lists are paged.
	page := owner.do("GET", "/users?limit=2", nil, 200)
	if len(page.body["items"].([]any)) != 2 || page.body["next_cursor"] == nil {
		t.Fatalf("paging: %v", page.body)
	}
	rest := owner.do("GET", "/users?limit=100&cursor="+page.body["next_cursor"].(string), nil, 200)
	if len(rest.body["items"].([]any)) != 2 || rest.body["next_cursor"] != nil {
		t.Fatalf("second page: %v", rest.body)
	}
}

func policyBody(name string) map[string]any {
	return map[string]any{"name": name, "allowed_capabilities": []string{"control", "view"}, "unattended_allowed": false,
		"browser_unattended_allowed": false, "max_session_seconds": 3600, "approval_timeout_seconds": 60}
}

func TestPoliciesAndGroups(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()

	// First start made one policy and one group. The policy lets a new server be used at
	// once, with everything a browser can do.
	policies := owner.do("GET", "/policies", nil, 200).body["items"].([]any)
	if len(policies) != 1 || fmt.Sprint(policies[0].(map[string]any)["allowed_capabilities"]) != "[view control clipboard files browse audio]" {
		t.Fatalf("default policy: %v", policies)
	}

	bad := policyBody("Bad")
	bad["allowed_capabilities"] = []string{"view", "root"}
	owner.do("POST", "/policies", bad, 400)
	bad = policyBody("Bad")
	bad["browser_unattended_allowed"] = true
	owner.do("POST", "/policies", bad, 400)
	bad = policyBody("Bad")
	bad["max_session_seconds"] = 999999
	owner.do("POST", "/policies", bad, 400)
	bad = policyBody("Bad")
	bad["allowed_capabilities"] = []string{"view", "view"}
	owner.do("POST", "/policies", bad, 400)

	created := owner.do("POST", "/policies", policyBody("Support"), 201)
	id := created.body["id"].(string)
	if fmt.Sprint(created.body["allowed_capabilities"]) != "[view control]" {
		t.Fatalf("capabilities were not cleaned: %v", created.body["allowed_capabilities"])
	}
	owner.do("POST", "/policies", policyBody("support"), 409)

	// Editing needs the revision, and a stale one is refused.
	owner.do("PATCH", "/policies/"+id, policyBody("Support"), 428)
	owner.header = map[string]string{"If-Match": "1"}
	if rev := owner.do("PATCH", "/policies/"+id, policyBody("Support 2"), 200).body["revision"]; rev != float64(2) {
		t.Fatalf("revision %v", rev)
	}
	if got := owner.do("PATCH", "/policies/"+id, policyBody("Support 3"), 412).code(); got != "CHANGED" {
		t.Fatalf("got %s", got)
	}
	owner.do("PATCH", "/policies/"+uuid.NewString(), policyBody("X"), 404)
	owner.header = nil

	owner.do("POST", "/groups", map[string]any{"name": "Office", "policy_id": uuid.NewString()}, 400)
	group := owner.do("POST", "/groups", map[string]any{"name": "Office", "policy_id": id}, 201).body["id"].(string)
	owner.do("POST", "/groups", map[string]any{"name": "office", "policy_id": id}, 409)
	owner.do("PATCH", "/groups/"+group, map[string]any{"name": "Office 2", "description": "Front desk", "policy_id": id}, 200)

	_, techID := hn.member(owner, "tech", "technician")
	owner.do("PUT", "/groups/"+group+"/members", map[string]any{"items": []any{map[string]any{"user_id": uuid.NewString(), "capabilities": []string{"view"}}}}, 400)
	owner.do("PUT", "/groups/"+group+"/members", map[string]any{"items": []any{map[string]any{"user_id": techID, "capabilities": []string{"view", "fly"}}}}, 400)
	owner.do("PUT", "/groups/"+group+"/members", map[string]any{"items": []any{map[string]any{"user_id": techID, "capabilities": []string{"control", "view"}}}}, 200)
	members := owner.do("GET", "/groups/"+group+"/members", nil, 200).body["items"].([]any)
	if len(members) != 1 || fmt.Sprint(members[0].(map[string]any)["capabilities"]) != "[view control]" {
		t.Fatalf("members: %v", members)
	}

	// A group with a device cannot be deleted; an empty one can.
	hn.enroll(owner, group)
	if got := owner.do("DELETE", "/groups/"+group, nil, 409).code(); got != "GROUP_NOT_EMPTY" {
		t.Fatalf("got %s", got)
	}
	empty := owner.do("POST", "/groups", map[string]any{"name": "Empty", "policy_id": id}, 201).body["id"].(string)
	owner.do("DELETE", "/groups/"+empty, nil, 204)
	owner.do("DELETE", "/groups/"+empty, nil, 404)
}

// The line a person pastes into the app: this server's address as they reach it, and the code.
func TestEnrollmentGivesAJoinLine(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	group := hn.defaultGroup(owner)
	made := func() (string, string) {
		t.Helper()
		body := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body
		return body["join_line"].(string), body["code"].(string)
	}
	if line, code := made(); line != "http://example.com#"+code {
		t.Fatalf("join line %q", line)
	}
	owner.header = map[string]string{"X-Forwarded-Proto": "https"}
	if line, code := made(); line != "https://example.com#"+code {
		t.Fatalf("behind a proxy with TLS: %q", line)
	}
	owner.header = nil
	hn.s.cfg.PublicURL = "https://remvanta.example.org"
	if line, code := made(); line != "https://remvanta.example.org#"+code {
		t.Fatalf("with a public address set: %q", line)
	}
	// A code adds a computer with nobody accepting it: a stolen sign-in alone must not make one.
	hn.advance(11 * time.Minute)
	if res := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 403); res.code() != "STEP_UP_REQUIRED" {
		t.Fatalf("an old proof was enough: %s", res.raw)
	}
	hn.stepUp(owner, secret)
	made()
}

func TestEnrollmentProof(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	group := hn.defaultGroup(owner)
	code := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
	d := &testDevice{}
	d.key, d.pub = newKey(t)
	other, _ := newKey(t)

	// A proof made with another key, or for another code, is refused and does not spend the code.
	wrongKey := hn.enrollBody(d, code, code)
	_, nonce := hn.challenge()
	wrongKey["proof"] = hn.sign(other, secure.EnrollMessage(code, nonce, d.pub))
	if got := hn.client().do("POST", "/agent/enroll", wrongKey, 400).code(); got != "ENROLLMENT_INVALID" {
		t.Fatalf("got %s", got)
	}
	hn.client().do("POST", "/agent/enroll", hn.enrollBody(d, code, "AAAA-AAAA-AAAA-AAAA-AAAA"), 400)
	hn.client().do("POST", "/agent/enroll", hn.enrollBody(d, "AAAA-AAAA-AAAA-AAAA-AAAA", "AAAA-AAAA-AAAA-AAAA-AAAA"), 400)

	// A challenge works once.
	body := hn.enrollBody(d, code, code)
	res := hn.client().do("POST", "/agent/enroll", body, 201)
	dev := res.body["device"].(map[string]any)
	if dev["status"] != "OFFLINE" || dev["key_fingerprint"] != secure.Fingerprint(d.pub) || dev["verification_code"] != secure.VerificationCode(d.pub) {
		t.Fatalf("device: %v", dev)
	}
	hn.client().do("POST", "/agent/enroll", body, 400)

	// The code works once, even with a fresh challenge and a new key.
	d2 := &testDevice{}
	d2.key, d2.pub = newKey(t)
	hn.client().do("POST", "/agent/enroll", hn.enrollBody(d2, code, code), 400)

	// A key that is already enrolled cannot be enrolled again.
	code2 := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
	if got := hn.client().do("POST", "/agent/enroll", hn.enrollBody(d, code2, code2), 409).code(); got != "KEY_ALREADY_ENROLLED" {
		t.Fatalf("got %s", got)
	}

	// A code expires after ten minutes.
	code3 := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
	hn.advance(enrollmentTTL + time.Second)
	hn.client().do("POST", "/agent/enroll", hn.enrollBody(d2, code3, code3), 400)

	// The code is never stored or logged in the clear.
	var leaked int
	if err := hn.s.db.QueryRow(context.Background(), `SELECT count(*) FROM audit_events WHERE metadata::text ILIKE '%' || $1 || '%'`, code).Scan(&leaked); err != nil || leaked != 0 {
		t.Fatalf("enrollment code found in the audit log (%d, %v)", leaked, err)
	}
}

func TestDeviceAuthHeartbeatAndRevoke(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	d := hn.enroll(owner, hn.defaultGroup(owner))

	// A signature from another key, or for another device, gets no token.
	other, _ := newKey(t)
	id, nonce := hn.challenge()
	hn.client().do("POST", "/agent/auth", map[string]any{"challenge_id": id, "device_id": d.id,
		"signature": hn.sign(other, secure.DeviceAuthMessage(uuid.MustParse(d.id), nonce))}, 401)
	id, nonce = hn.challenge()
	hn.client().do("POST", "/agent/auth", map[string]any{"challenge_id": id, "device_id": d.id,
		"signature": hn.sign(d.key, secure.DeviceAuthMessage(uuid.New(), nonce))}, 401)
	// An enrollment proof cannot be replayed as a sign-in.
	id, nonce = hn.challenge()
	hn.client().do("POST", "/agent/auth", map[string]any{"challenge_id": id, "device_id": d.id,
		"signature": hn.sign(d.key, secure.EnrollMessage("x", nonce, d.pub))}, 401)

	agent := hn.client()
	agent.do("POST", "/agent/heartbeat", heartbeat, 401)
	agent.bearer = hn.deviceToken(d)
	if st := agent.do("POST", "/agent/heartbeat", heartbeat, 200).body["status"]; st != "ONLINE" {
		t.Fatalf("status %v", st)
	}
	got := owner.do("GET", "/devices/"+d.id, nil, 200).body
	if got["status"] != "ONLINE" || fmt.Sprint(got["capabilities"]) != "[view control]" {
		t.Fatalf("device after heartbeat: %v", got)
	}
	denied := map[string]any{}
	for k, v := range heartbeat {
		denied[k] = v
	}
	denied["readiness"] = map[string]any{"screen": "denied", "control": "unknown", "audio": "unsupported", "note": "Screen Recording is off"}
	if st := agent.do("POST", "/agent/heartbeat", denied, 200).body["status"]; st != "NEEDS_PERMISSION" {
		t.Fatalf("status %v", st)
	}
	hn.advance(offlineAfter + time.Second)
	if st := owner.do("GET", "/devices/"+d.id, nil, 200).body["status"]; st != "OFFLINE" {
		t.Fatalf("a silent device shows %v", st)
	}

	// The token is short-lived.
	hn.advance(deviceTokenTTL)
	agent.do("POST", "/agent/heartbeat", heartbeat, 401)
	agent.bearer = hn.deviceToken(d)
	agent.do("POST", "/agent/heartbeat", heartbeat, 200)

	// Revoking ends the token and the key at once.
	owner.do("PATCH", "/devices/"+d.id, map[string]any{"name": "Studio Mac"}, 200)
	hn.stepUp(owner, secret)
	owner.do("DELETE", "/devices/"+d.id, nil, 204)
	agent.do("POST", "/agent/heartbeat", heartbeat, 401)
	id, nonce = hn.challenge()
	hn.client().do("POST", "/agent/auth", map[string]any{"challenge_id": id, "device_id": d.id,
		"signature": hn.sign(d.key, secure.DeviceAuthMessage(uuid.MustParse(d.id), nonce))}, 401)
	owner.do("GET", "/devices/"+d.id, nil, 404)
	owner.do("DELETE", "/devices/"+d.id, nil, 404)
}

func TestDeviceVisibilityFollowsGroups(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	groupA := hn.defaultGroup(owner)
	policy := owner.do("GET", "/policies", nil, 200).body["items"].([]any)[0].(map[string]any)["id"].(string)
	groupB := owner.do("POST", "/groups", map[string]any{"name": "B", "policy_id": policy}, 201).body["id"].(string)
	a, b := hn.enroll(owner, groupA), hn.enroll(owner, groupB)

	tech, techID := hn.member(owner, "tech", "technician")
	if n := len(tech.do("GET", "/devices", nil, 200).body["items"].([]any)); n != 0 {
		t.Fatalf("a technician in no group sees %d devices", n)
	}
	owner.do("PUT", "/groups/"+groupA+"/members", map[string]any{"items": []any{map[string]any{"user_id": techID, "capabilities": []string{"view"}}}}, 200)
	items := tech.do("GET", "/devices", nil, 200).body["items"].([]any)
	if len(items) != 1 || items[0].(map[string]any)["id"] != a.id {
		t.Fatalf("technician sees %v", items)
	}
	tech.do("GET", "/devices/"+a.id, nil, 200)
	// Another group's device is "not found", not "forbidden": its existence does not leak.
	if got := tech.do("GET", "/devices/"+b.id, nil, 404).code(); got != "NOT_FOUND" {
		t.Fatalf("got %s", got)
	}
	tech.do("PATCH", "/devices/"+a.id, map[string]any{"name": "Mine"}, 403)
	tech.do("DELETE", "/devices/"+a.id, nil, 403)
	if n := len(tech.do("GET", "/devices?group_id="+groupB, nil, 200).body["items"].([]any)); n != 0 {
		t.Fatal("the group filter showed another group's devices")
	}

	// Moving the device moves who can see it. Search treats % as text.
	owner.do("PATCH", "/devices/"+a.id, map[string]any{"group_id": uuid.NewString()}, 400)
	owner.do("PATCH", "/devices/"+a.id, map[string]any{"group_id": groupB}, 200)
	tech.do("GET", "/devices/"+a.id, nil, 404)
	if n := len(owner.do("GET", "/devices?q=mac", nil, 200).body["items"].([]any)); n != 2 {
		t.Fatalf("search found %d", n)
	}
	if n := len(owner.do("GET", "/devices?q=%25", nil, 200).body["items"].([]any)); n != 0 {
		t.Fatalf("a %% in the search matched %d devices", n)
	}
}

func TestAudit(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	policy := owner.do("GET", "/policies", nil, 200).body["items"].([]any)[0].(map[string]any)["id"].(string)
	owner.do("POST", "/groups", map[string]any{"name": "=HYPERLINK(\"http://evil\")", "policy_id": policy}, 201)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": "wrong-password-1"}, 401)
	auditor, _ := hn.member(owner, "aud", "auditor")
	auditor.do("GET", "/users", nil, 403)

	all := auditor.do("GET", "/audit?limit=100", nil, 200).body["items"].([]any)
	seen := map[string]bool{}
	for _, item := range all {
		e := item.(map[string]any)
		seen[e["event"].(string)+"/"+e["outcome"].(string)] = true
	}
	for _, want := range []string{"owner.created/success", "auth.login/success", "auth.login/failure", "account.mfa_enabled/success",
		"group.created/success", "user.invited/success", "user.invitation_accepted/success"} {
		if !seen[want] {
			t.Errorf("no audit event %s in %v", want, seen)
		}
	}
	if first := all[0].(map[string]any)["event"]; first != "auth.login" {
		t.Errorf("newest event first: got %v", first)
	}
	failures := auditor.do("GET", "/audit?outcome=failure&event=auth.login", nil, 200).body["items"].([]any)
	if len(failures) != 1 {
		t.Fatalf("filter returned %d", len(failures))
	}
	page := auditor.do("GET", "/audit?limit=2", nil, 200)
	next := auditor.do("GET", "/audit?limit=2&cursor="+page.body["next_cursor"].(string), nil, 200).body["items"].([]any)
	if next[0].(map[string]any)["id"] != all[2].(map[string]any)["id"] {
		t.Fatal("the second page does not continue from the first")
	}
	auditor.do("GET", "/audit?from=yesterday", nil, 400)

	// Nothing secret is in the log.
	raw := string(auditor.do("GET", "/audit?limit=100", nil, 200).raw)
	for _, secret := range []string{ownerPassword, "wrong-password-1", "aud-password-123"} {
		if strings.Contains(raw, secret) {
			t.Fatalf("the audit log contains a password")
		}
	}

	// CSV export: formula cells are neutralized, and the export is itself logged.
	res := auditor.do("GET", "/audit/export", nil, 200)
	rows, err := csv.NewReader(bytes.NewReader(res.raw)).ReadAll()
	if err != nil || len(rows) < 5 || rows[0][0] != "time" {
		t.Fatalf("csv: %v %v", err, rows)
	}
	found := false
	for _, row := range rows {
		for _, cell := range row {
			if strings.HasPrefix(cell, "=") || strings.HasPrefix(cell, "+") || strings.HasPrefix(cell, "@") {
				t.Fatalf("a cell would run as a formula: %q", cell)
			}
			if strings.Contains(cell, "HYPERLINK") {
				found = true
			}
		}
	}
	if !found {
		t.Fatal("the test group name is not in the export")
	}
	if n := len(owner.do("GET", "/audit?event=audit.exported", nil, 200).body["items"].([]any)); n != 1 {
		t.Fatalf("export logged %d times", n)
	}
}

func TestBadRequests(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	send := func(body string, want int) {
		t.Helper()
		req := httptest.NewRequest("POST", "/api/v1/policies", strings.NewReader(body))
		req.AddCookie(&http.Cookie{Name: cookieName, Value: owner.cookie})
		req.Header.Set("X-CSRF-Token", owner.csrf)
		rec := httptest.NewRecorder()
		hn.h.ServeHTTP(rec, req)
		if rec.Code != want {
			t.Fatalf("body %.40q: status %d, want %d", body, rec.Code, want)
		}
	}
	send(`{"name":"x","surprise":true}`, 400) // unknown field
	send(`{"name":"x"} {"again":1}`, 400)     // trailing data
	send(`not json`, 400)
	send(`{"name":"`+strings.Repeat("a", maxBodyBytes)+`"}`, 400) // too large
	owner.do("GET", "/users?limit=1000", nil, 400)
	owner.do("GET", "/devices/not-a-uuid", nil, 404)

	res := hn.client().do("GET", "/server/info", nil, 200)
	for _, h := range []string{"X-Content-Type-Options", "X-Frame-Options", "Content-Security-Policy", "X-Request-Id"} {
		if res.header.Get(h) == "" {
			t.Errorf("missing header %s", h)
		}
	}
	rec := httptest.NewRecorder()
	hn.h.ServeHTTP(rec, httptest.NewRequest("GET", "/api/v1/nope", nil))
	if rec.Code != 404 || !strings.Contains(rec.Body.String(), "NOT_FOUND") {
		t.Fatalf("unknown API path: %d %s", rec.Code, rec.Body)
	}
	for _, path := range []string{"/healthz", "/readyz"} {
		rec := httptest.NewRecorder()
		hn.h.ServeHTTP(rec, httptest.NewRequest("GET", path, nil))
		if rec.Code != 200 {
			t.Fatalf("%s: %d", path, rec.Code)
		}
	}
}

func TestForwardedAddressNeedsATrustedProxy(t *testing.T) {
	hn := newHarness(t)
	if got := hn.s.clientIP("203.0.113.9:1234", "10.0.0.1"); got != "203.0.113.9" {
		t.Fatalf("an untrusted peer set the client address: %s", got)
	}
	hn.s.cfg.TrustedProxies = mustPrefixes("172.16.0.0/12")
	if got := hn.s.clientIP("172.18.0.2:1234", "198.51.100.5, 172.18.0.3"); got != "198.51.100.5" {
		t.Fatalf("got %s", got)
	}
	if got := hn.s.clientIP("172.18.0.2:1234", "1.2.3.4, 198.51.100.5"); got != "198.51.100.5" {
		t.Fatalf("a client-supplied first hop was believed: %s", got)
	}
}

func TestRestartKeepsTheOwnerPassword(t *testing.T) {
	hn := newHarness(t)
	cfg := hn.s.cfg
	cfg.AdminPassword = "a-different-password-in-env"
	again, err := New(context.Background(), cfg, slog.New(slog.NewTextHandler(io.Discard, nil)))
	if err != nil {
		t.Fatal(err)
	}
	defer again.Close()
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": "a-different-password-in-env"}, 401)
	hn.client().do("POST", "/auth/login", map[string]any{"identifier": "owner", "password": ownerPassword}, 200)
}

func TestBootstrapRefusesWeakOwner(t *testing.T) {
	hn := newHarness(t)
	for _, password := range []string{"short", "change-me-to-a-long-password"} {
		if _, err := hn.s.db.Exec(context.Background(), "DELETE FROM audit_events; DELETE FROM users"); err != nil {
			t.Fatal(err)
		}
		cfg := hn.s.cfg
		cfg.AdminPassword = password
		if s, err := New(context.Background(), cfg, slog.New(slog.NewTextHandler(io.Discard, nil))); err == nil {
			s.Close()
			t.Fatalf("the server started with the owner password %q", password)
		}
	}
}

func mustPrefixes(values ...string) []netip.Prefix {
	var out []netip.Prefix
	for _, v := range values {
		out = append(out, netip.MustParsePrefix(v))
	}
	return out
}

// A computer hands itself over to a new key: the Windows app, when the system service
// takes over the PC it added. The new device has the old one's name and group, the old
// one is gone, and nobody had to make a code in the console.
func TestAComputerTakesItselfOff(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	group := hn.defaultGroup(owner)
	hn.client().do("POST", "/agent/leave", nil, 401)
	stays, goes := hn.enroll(owner, group), hn.enroll(owner, group)
	agent := hn.client()
	agent.bearer = hn.deviceToken(goes)
	agent.do("POST", "/agent/leave", nil, 204)
	// It is off the list, its token is worth nothing, and nobody else is touched.
	owner.do("GET", "/devices/"+goes.id, nil, 404)
	agent.do("POST", "/agent/leave", nil, 401)
	owner.do("GET", "/devices/"+stays.id, nil, 200)
	items := owner.do("GET", "/audit?event=device.left", nil, 200).body["items"].([]any)
	if len(items) != 1 || items[0].(map[string]any)["device_id"] != goes.id {
		t.Fatalf("audit %v", items)
	}
}

func TestHandoverMovesADeviceToANewKey(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	group := hn.defaultGroup(owner)
	// A Windows PC, as its app added it.
	windows := func(d *testDevice, code string) map[string]any {
		body := hn.enrollBody(d, code, code)
		body["platform"] = "windows"
		return body
	}
	old := &testDevice{}
	old.key, old.pub = newKey(t)
	first := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
	old.id = hn.client().do("POST", "/agent/enroll", windows(old, first), 201).body["device"].(map[string]any)["id"].(string)

	// Only the device itself can ask, and only a Windows PC: nothing else has a service to hand over to.
	hn.client().do("POST", "/agent/handover", nil, 401)
	mac := hn.client()
	mac.bearer = hn.deviceToken(hn.enroll(owner, group))
	mac.do("POST", "/agent/handover", nil, 404)
	agent := hn.client()
	agent.bearer = hn.deviceToken(old)
	res := agent.do("POST", "/agent/handover", nil, 201).body
	code := res["code"].(string)
	if line, _ := res["join_line"].(string); !strings.HasSuffix(line, "#"+code) {
		t.Fatalf("join line %q", line)
	}
	// Asking again makes the first code worthless: one way in at a time.
	earlier := code
	code = agent.do("POST", "/agent/handover", nil, 201).body["code"].(string)
	stale := &testDevice{}
	stale.key, stale.pub = newKey(t)
	hn.client().do("POST", "/agent/enroll", windows(stale, earlier), 400)
	// The code is for the same kind of computer only.
	other := &testDevice{}
	other.key, other.pub = newKey(t)
	hn.client().do("POST", "/agent/enroll", hn.enrollBody(other, code, code), 400)
	owner.do("GET", "/devices/"+old.id, nil, 200)
	// The PC is moved to another group while the code waits: the new device is where the PC is now.
	policy := owner.do("GET", "/policies", nil, 200).body["items"].([]any)[0].(map[string]any)["id"].(string)
	group = owner.do("POST", "/groups", map[string]any{"name": "Moved here", "policy_id": policy}, 201).body["id"].(string)
	owner.do("PATCH", "/devices/"+old.id, map[string]any{"group_id": group}, 200)

	next := &testDevice{}
	next.key, next.pub = newKey(t)
	body := windows(next, code)
	body["name"] = "Whatever the new program calls it"
	made := hn.client().do("POST", "/agent/enroll", body, 201).body["device"].(map[string]any)
	next.id = made["id"].(string)
	if made["name"] != "Mac mini" || made["group_id"] != group || next.id == old.id {
		t.Fatalf("the new device: %v", made)
	}
	if made["handover_from"] != old.id {
		t.Fatalf("the new device does not say whose place it took: %v", made)
	}
	// The app on that PC keeps its own entry, to connect to other computers from there. It
	// is marked as an app only: it says so in its name, offers nothing, and its word about
	// what it can share is not taken any more.
	// Whatever it says about itself from now on, also that it lets people in alone.
	eager := map[string]any{}
	for k, v := range heartbeat {
		eager[k] = v
	}
	eager["unattended_enabled"] = true
	agent.do("POST", "/agent/heartbeat", eager, 200)
	app := owner.do("GET", "/devices/"+old.id, nil, 200).body
	if app["name"] != "Mac mini (app)" || app["app_only"] != true || fmt.Sprint(app["capabilities"]) != "[]" || app["unattended_enabled"] != false {
		t.Fatalf("the app's own entry: %v", app)
	}
	if made["app_only"] == true {
		t.Fatalf("the PC itself is marked as an app only: %v", made)
	}
	// An app-only entry has no place to hand over.
	agent.do("POST", "/agent/handover", nil, 404)
	// The new one works, and the code is spent.
	fresh := hn.client()
	fresh.bearer = hn.deviceToken(next)
	fresh.do("POST", "/agent/heartbeat", heartbeat, 200)
	again := &testDevice{}
	again.key, again.pub = newKey(t)
	hn.client().do("POST", "/agent/enroll", windows(again, code), 400)
	// The audit log says what happened.
	events := owner.do("GET", "/audit?event=device.replaced", nil, 200).body["items"].([]any)
	if len(events) != 1 {
		t.Fatalf("audit: %v", events)
	}
}

// When the PC's own entry is removed (the service is gone, or the owner took the PC out),
// the app there is an ordinary computer again: it can be shared, and can hand over anew.
func TestTheAppIsAComputerAgainOnceTheServicesEntryIsRemoved(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	group := hn.defaultGroup(owner)
	windows := func(d *testDevice, code string) map[string]any {
		body := hn.enrollBody(d, code, code)
		body["platform"] = "windows"
		return body
	}
	old := &testDevice{}
	old.key, old.pub = newKey(t)
	first := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
	old.id = hn.client().do("POST", "/agent/enroll", windows(old, first), 201).body["device"].(map[string]any)["id"].(string)
	agent := hn.client()
	agent.bearer = hn.deviceToken(old)
	code := agent.do("POST", "/agent/handover", nil, 201).body["code"].(string)
	next := &testDevice{}
	next.key, next.pub = newKey(t)
	made := hn.client().do("POST", "/agent/enroll", windows(next, code), 201).body["device"].(map[string]any)
	hn.stepUp(owner, secret)
	owner.do("DELETE", "/devices/"+made["id"].(string), nil, 204)
	agent.do("POST", "/agent/heartbeat", heartbeat, 200)
	app := owner.do("GET", "/devices/"+old.id, nil, 200).body
	if app["name"] != "Mac mini" || app["app_only"] == true || len(app["capabilities"].([]any)) == 0 {
		t.Fatalf("the app's entry after the PC's entry was removed: %v", app)
	}
	agent.do("POST", "/agent/handover", nil, 201)
}

// authBody is a device sign-in signed with this key, which need not be the device's own.
func (hn *harness) authBody(id string, key *ecdsa.PrivateKey) map[string]any {
	challenge, nonce := hn.challenge()
	return map[string]any{"challenge_id": challenge, "device_id": id, "signature": hn.sign(key, secure.DeviceAuthMessage(uuid.MustParse(id), nonce))}
}

// A computer that was removed keeps asking with its old key. It is told so, and its tries do
// not lock out the other computers behind the same address.
func TestARemovedDeviceIsToldAndLocksNobodyOut(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	group := hn.defaultGroup(owner)
	gone, other := hn.enroll(owner, group), hn.enroll(owner, group)
	hn.stepUp(owner, secret)
	owner.do("DELETE", "/devices/"+gone.id, nil, 204)
	for range 12 {
		if code := hn.client().do("POST", "/agent/auth", hn.authBody(gone.id, gone.key), 401).code(); code != "DEVICE_REMOVED" {
			t.Fatalf("a removed device gets %s", code)
		}
	}
	hn.deviceToken(other)
	// Each try needs a nonce of its own, like any sign-in.
	body := hn.authBody(gone.id, gone.key)
	hn.client().do("POST", "/agent/auth", body, 401)
	if code := hn.client().do("POST", "/agent/auth", body, 401).code(); code != "UNAUTHENTICATED" {
		t.Fatalf("a used challenge gets %s", code)
	}
}

// Whoever cannot prove the key of a device learns nothing, and is counted: for a device that
// was removed as for one that is here. The limit answers failures only: a computer with the
// right key gets in whatever others behind its address do.
func TestAWrongKeyIsCountedAndNotTold(t *testing.T) {
	for _, removed := range []bool{true, false} {
		hn := newHarness(t)
		owner, secret, _ := hn.owner()
		group := hn.defaultGroup(owner)
		d, other := hn.enroll(owner, group), hn.enroll(owner, group)
		if removed {
			hn.stepUp(owner, secret)
			owner.do("DELETE", "/devices/"+d.id, nil, 204)
		}
		wrong, _ := newKey(t)
		for range 10 {
			if code := hn.client().do("POST", "/agent/auth", hn.authBody(d.id, wrong), 401).code(); code != "UNAUTHENTICATED" {
				t.Fatalf("removed %v: %s", removed, code)
			}
		}
		hn.client().do("POST", "/agent/auth", hn.authBody(d.id, wrong), 429)
		hn.deviceToken(other)
		if removed {
			if code := hn.client().do("POST", "/agent/auth", hn.authBody(d.id, d.key), 401).code(); code != "DEVICE_REMOVED" {
				t.Fatalf("a removed device at a full limit gets %s", code)
			}
		}
		// A good sign-in takes nothing off the count, and a refused one uses its challenge up.
		body := hn.authBody(d.id, wrong)
		hn.client().do("POST", "/agent/auth", body, 429)
		body["signature"] = hn.authBody(d.id, d.key)["signature"]
		hn.client().do("POST", "/agent/auth", body, 429)
		var left int
		if err := hn.s.db.QueryRow(context.Background(), `SELECT count(*) FROM challenges WHERE id=$1`, body["challenge_id"]).Scan(&left); err != nil || left != 0 {
			t.Fatalf("a refused challenge is still there: %d, %v", left, err)
		}
	}
}

// A challenge nobody gave out proves nothing and guesses nothing. Anybody can send one.
func TestAnUnknownChallengeIsNotCounted(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	d := hn.enroll(owner, hn.defaultGroup(owner))
	body := hn.authBody(d.id, d.key)
	for range 12 {
		body["challenge_id"] = uuid.NewString()
		if code := hn.client().do("POST", "/agent/auth", body, 401).code(); code != "UNAUTHENTICATED" {
			t.Fatalf("got %s", code)
		}
	}
	// One that ran out is not known either.
	for range 12 {
		body = hn.authBody(d.id, d.key)
		hn.advance(challengeTTL + time.Second)
		hn.client().do("POST", "/agent/auth", body, 401)
	}
}

// Many at once with one signed challenge: it is good for one token.
func TestAChallengeIsGoodForOneSignInAlsoAtOnce(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	d := hn.enroll(owner, hn.defaultGroup(owner))
	payload, _ := json.Marshal(hn.authBody(d.id, d.key))
	var wg sync.WaitGroup
	var good atomic.Int32
	for range 8 {
		wg.Go(func() {
			req := httptest.NewRequest("POST", "/api/v1/agent/auth", bytes.NewReader(payload))
			req.Header.Set("Content-Type", "application/json")
			rec := httptest.NewRecorder()
			hn.h.ServeHTTP(rec, req)
			if rec.Code == http.StatusOK {
				good.Add(1)
			}
		})
	}
	wg.Wait()
	if good.Load() != 1 {
		t.Fatalf("%d tokens for one challenge", good.Load())
	}
}

// After an older backup was restored the server knows none of the computers added since.
// Several of them behind one address must not shut out the one that is accepted again.
func TestDevicesTheServerDoesNotKnowLockNobodyOut(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	other := hn.enroll(owner, hn.defaultGroup(owner))
	for range 4 {
		id := uuid.NewString()
		key, _ := newKey(t)
		for range 4 {
			if code := hn.client().do("POST", "/agent/auth", hn.authBody(id, key), 401).code(); code != "UNAUTHENTICATED" {
				t.Fatalf("an unknown device gets %s", code)
			}
		}
	}
	hn.deviceToken(other)
}

// handedOver is a Windows PC that its app added and the service then took over: the app's own
// entry and the PC's. The app says that it is this version.
func (hn *harness) handedOver(owner *client, group, version string) (app, pc *testDevice) {
	hn.t.Helper()
	app, pc = &testDevice{}, &testDevice{}
	app.key, app.pub = newKey(hn.t)
	pc.key, pc.pub = newKey(hn.t)
	enroll := func(d *testDevice, code string) {
		body := hn.enrollBody(d, code, code)
		body["platform"], body["agent_version"] = "windows", version
		d.id = hn.client().do("POST", "/agent/enroll", body, 201).body["device"].(map[string]any)["id"].(string)
	}
	enroll(app, owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string))
	agent := hn.client()
	agent.bearer = hn.deviceToken(app)
	enroll(pc, agent.do("POST", "/agent/handover", nil, 201).body["code"].(string))
	return app, pc
}

// The app learns at its sign-in that the service has taken its place, and that it no longer has.
func TestADeviceIsToldAtSignInWhetherItIsAnAppOnly(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	app, pc := hn.handedOver(owner, hn.defaultGroup(owner), "0.10.0")
	told := func(d *testDevice) any {
		return hn.client().do("POST", "/agent/auth", hn.authBody(d.id, d.key), 200).body["app_only"]
	}
	if a, b := told(app), told(pc); a != true || b != false {
		t.Fatalf("app_only: the app is told %v, the PC %v", a, b)
	}
	hn.stepUp(owner, secret)
	owner.do("DELETE", "/devices/"+pc.id, nil, 204)
	if a := told(app); a != false {
		t.Fatalf("app_only after the way back: %v", a)
	}
}

// The app's hidden entry goes where its PC goes: else the old group could not be deleted and
// nothing would say why, and the way back would lead to the people of the old group.
func TestTheAppsEntryMovesWithItsPC(t *testing.T) {
	for version, goes := range map[string]bool{"0.10.0": false, "0.11.0": true} {
		hn := newHarness(t)
		owner, secret, _ := hn.owner()
		policy := owner.do("GET", "/policies", nil, 200).body["items"].([]any)[0].(map[string]any)["id"].(string)
		group := func(name string) string {
			return owner.do("POST", "/groups", map[string]any{"name": name, "policy_id": policy}, 201).body["id"].(string)
		}
		in := func(d *testDevice) any { return owner.do("GET", "/devices/"+d.id, nil, 200).body["group_id"] }
		first, second, third := group("First"), group("Second"), group("Third")
		app, pc := hn.handedOver(owner, first, version)
		owner.do("PATCH", "/devices/"+pc.id, map[string]any{"group_id": second}, 200)
		if in(app) != second {
			t.Fatalf("%s: the app's entry is in %v, its PC in %v", version, in(app), in(pc))
		}
		owner.do("DELETE", "/groups/"+first, nil, 204)
		// One that a server before 0.11 left behind follows at the latest when its PC is removed.
		if _, err := hn.s.db.Exec(context.Background(), `UPDATE devices SET group_id=$2 WHERE id=$1`, app.id, third); err != nil {
			t.Fatal(err)
		}
		hn.stepUp(owner, secret)
		owner.do("DELETE", "/devices/"+pc.id, nil, 204)
		// Also when it is removed with its PC: nothing hidden keeps a group from being deleted.
		owner.do("DELETE", "/groups/"+third, nil, 204)
		if goes {
			owner.do("GET", "/devices/"+app.id, nil, 404)
			continue
		}
		if in(app) != second {
			t.Fatalf("after the way back the app's entry is in %v, its PC was in %v", in(app), second)
		}
		// By then it is a computer of its own: it moves alone.
		fourth := group("Fourth")
		owner.do("PATCH", "/devices/"+app.id, map[string]any{"group_id": fourth}, 200)
		if in(app) != fourth {
			t.Fatalf("an ordinary computer did not move: %v", in(app))
		}
	}
}

// An app from 0.11 on offers to add the PC again, which makes a new entry. Its old one goes
// with the PC, or the PC would be in the list twice.
func TestRemovingAPCRemovesTheEntryOfANewAppToo(t *testing.T) {
	for version, goes := range map[string]bool{"0.10.0": false, "0.11.0": true, "0.11.0-test": true, "dev": true} {
		hn := newHarness(t)
		owner, secret, _ := hn.owner()
		app, pc := hn.handedOver(owner, hn.defaultGroup(owner), version)
		agent := hn.client()
		agent.bearer = hn.deviceToken(app)
		hn.stepUp(owner, secret)
		owner.do("DELETE", "/devices/"+pc.id, nil, 204)
		left := len(owner.do("GET", "/devices?app_only=true", nil, 200).body["items"].([]any))
		events := len(owner.do("GET", "/audit?event=device.revoked", nil, 200).body["items"].([]any))
		if !goes {
			agent.do("POST", "/agent/heartbeat", heartbeat, 200)
			if left != 1 || events != 1 {
				t.Fatalf("%s: %d devices left, %d audit lines", version, left, events)
			}
			continue
		}
		if left != 0 || events != 2 {
			t.Fatalf("%s: %d devices left, %d audit lines", version, left, events)
		}
		// Its token ends at once, and it is told why.
		agent.do("POST", "/agent/heartbeat", heartbeat, 401)
		if code := hn.client().do("POST", "/agent/auth", hn.authBody(app.id, app.key), 401).code(); code != "DEVICE_REMOVED" {
			t.Fatalf("%s: the app is told %s", version, code)
		}
	}
}

// Whoever has the old key of an app must not get its hidden entry back as a computer by saying
// that it is an older version.
func TestAHiddenEntrysVersionIsNeverLowered(t *testing.T) {
	for _, c := range []struct {
		had, says, shows string
		goes             bool // with its PC, as the entry of an app from 0.11 on does
	}{
		{"0.11.0", "0.10.0", "0.11.0", true}, {"0.12.0", "0.11.0", "0.12.0", true}, {"0.11.0", "dev", "0.11.0", true},
		{"dev", "0.10.0", "dev", true}, {"0.10.0", "0.9.0", "0.10.0", false}, {"0.10.0", "0.11.0", "0.11.0", true},
	} {
		hn := newHarness(t)
		owner, secret, _ := hn.owner()
		app, pc := hn.handedOver(owner, hn.defaultGroup(owner), c.had)
		says := func(d *testDevice, version string) any {
			agent, body := hn.client(), maps.Clone(heartbeat)
			agent.bearer, body["agent_version"] = hn.deviceToken(d), version
			agent.do("POST", "/agent/heartbeat", body, 200)
			return owner.do("GET", "/devices/"+d.id, nil, 200).body["agent_version"]
		}
		if got := says(app, c.says); got != c.shows {
			t.Fatalf("%s says %s: the entry shows %v", c.had, c.says, got)
		}
		// Any other computer shows what it runs, also after it went back to an older version.
		if got := says(pc, "0.9.0"); got != "0.9.0" {
			t.Fatalf("an ordinary computer shows %v", got)
		}
		hn.stepUp(owner, secret)
		owner.do("DELETE", "/devices/"+pc.id, nil, 204)
		want := 200
		if c.goes {
			want = 404
		}
		owner.do("GET", "/devices/"+app.id, nil, want)
	}
}

func TestVersionOlder(t *testing.T) {
	for _, c := range []struct {
		have, than string
		want       bool
	}{
		{"0.10.0", "0.11.0", true}, {"0.9.12", "0.11.0", true}, {"0.10.9-agent", "0.11.0", true},
		{"0.11.0", "0.11.0", false}, {"0.11.0-test", "0.11.0", false}, {"0.12.1", "0.11.0", false}, {"1.0.0", "0.11.0", false},
		// Without a release number nothing says that it is old.
		{"dev", "0.11.0", false}, {"", "0.11.0", false}, {"0.10", "0.11.0", false},
	} {
		if got := versionOlder(c.have, c.than); got != c.want {
			t.Errorf("versionOlder(%q, %q) = %v", c.have, c.than, got)
		}
	}
}

// The app's own entry on a PC that the service shares is not a computer anyone looks for:
// lists and counts leave it out, unless someone asks for it.
func TestAppOnlyEntriesAreLeftOutOfListsAndCounts(t *testing.T) {
	hn := newHarness(t)
	owner, secret, _ := hn.owner()
	group := hn.defaultGroup(owner)
	windows := func(d *testDevice, code string) map[string]any {
		body := hn.enrollBody(d, code, code)
		body["platform"] = "windows"
		return body
	}
	app, pc := &testDevice{}, &testDevice{}
	app.key, app.pub = newKey(t)
	pc.key, pc.pub = newKey(t)
	first := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
	app.id = hn.client().do("POST", "/agent/enroll", windows(app, first), 201).body["device"].(map[string]any)["id"].(string)
	agent := hn.client()
	agent.bearer = hn.deviceToken(app)
	code := agent.do("POST", "/agent/handover", nil, 201).body["code"].(string)
	pc.id = hn.client().do("POST", "/agent/enroll", windows(pc, code), 201).body["device"].(map[string]any)["id"].(string)
	// The app goes on reporting, so its entry is online and would be counted as such.
	agent.do("POST", "/agent/heartbeat", heartbeat, 200)

	ids := func(c *client, query string) string {
		found := []string{}
		for _, item := range c.do("GET", "/devices"+query, nil, 200).body["items"].([]any) {
			found = append(found, item.(map[string]any)["id"].(string))
		}
		return strings.Join(found, " ")
	}
	counted := func() string {
		g := owner.do("GET", "/groups", nil, 200).body["items"].([]any)[0].(map[string]any)
		return fmt.Sprint(owner.do("GET", "/overview", nil, 200).body["devices"], g["device_count"])
	}
	both := app.id + " " + pc.id
	for query, want := range map[string]string{
		"": pc.id, "?app_only=false": pc.id, "?app_only=true": both, "?group_id=" + group: pc.id, "?q=mac": pc.id,
		"?status=ONLINE": "", "?status=ONLINE&app_only=true": app.id, "?limit=1": pc.id,
	} {
		if got := ids(owner, query); got != want {
			t.Fatalf("GET /devices%s gave %q, want %q", query, got, want)
		}
	}
	owner.do("GET", "/devices?app_only=maybe", nil, 400)
	if got := counted(); got != "map[busy:0 needs_permission:0 offline:1 online:0] 1" {
		t.Fatalf("counts: %s", got)
	}
	// It is hidden, not refused: its page answers and it stays signed in.
	owner.do("GET", "/devices/"+app.id, nil, 200)
	hn.deviceToken(app)
	// Asking for it shows nobody more than they may see.
	tech, _ := hn.member(owner, "tech", "technician")
	if got := ids(tech, "?app_only=true"); got != "" {
		t.Fatalf("a technician in no group sees %s", got)
	}

	// Once the service's entry is removed, the app's is an ordinary computer again.
	hn.stepUp(owner, secret)
	owner.do("DELETE", "/devices/"+pc.id, nil, 204)
	agent.do("POST", "/agent/heartbeat", heartbeat, 200)
	if got := ids(owner, ""); got != app.id {
		t.Fatalf("after the service's entry was removed the list has %q", got)
	}
	if got := counted(); got != "map[busy:0 needs_permission:0 offline:0 online:1] 1" {
		t.Fatalf("counts afterwards: %s", got)
	}
}

// A Linux PC has a system service too (for a PC at its sign-in screen), so its app can
// hand the PC over just as on Windows. A Mac has none.
func TestALinuxPCHandsOverToItsServiceToo(t *testing.T) {
	hn := newHarness(t)
	owner, _, _ := hn.owner()
	group := hn.defaultGroup(owner)
	as := func(platform string, d *testDevice, code string) map[string]any {
		body := hn.enrollBody(d, code, code)
		body["platform"] = platform
		return body
	}
	add := func(platform string) *testDevice {
		d := &testDevice{}
		d.key, d.pub = newKey(t)
		code := owner.do("POST", "/enrollments", map[string]any{"group_id": group}, 201).body["code"].(string)
		d.id = hn.client().do("POST", "/agent/enroll", as(platform, d, code), 201).body["device"].(map[string]any)["id"].(string)
		return d
	}
	app := add("linux")
	agent := hn.client()
	agent.bearer = hn.deviceToken(app)
	code := agent.do("POST", "/agent/handover", nil, 201).body["code"].(string)
	// The code is for the same kind of computer only.
	wrong := &testDevice{}
	wrong.key, wrong.pub = newKey(t)
	hn.client().do("POST", "/agent/enroll", as("windows", wrong, code), 400)
	service := &testDevice{}
	service.key, service.pub = newKey(t)
	made := hn.client().do("POST", "/agent/enroll", as("linux", service, code), 201).body["device"].(map[string]any)
	if made["handover_from"] != app.id || made["platform"] != "linux" {
		t.Fatalf("the service's device: %v", made)
	}
	if was := owner.do("GET", "/devices/"+app.id, nil, 200).body; was["app_only"] != true {
		t.Fatalf("the app's entry: %v", was)
	}
	mac := hn.client()
	mac.bearer = hn.deviceToken(add("macos"))
	mac.do("POST", "/agent/handover", nil, 404)
}
