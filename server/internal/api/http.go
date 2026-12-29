package api

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

type pgconnCommandTag = pgconn.CommandTag

const (
	cookieName   = "rv_session"
	maxBodyBytes = 64 * 1024
)

var usernamePattern = regexp.MustCompile(`^[a-z0-9][a-z0-9._-]{1,62}$`)

// ---------------------------------------------------------------- errors

// apiError is an error with a fixed, safe message for the client. Anything else that a
// handler returns is logged and answered with a plain 500.
type apiError struct {
	Status  int
	Code    string
	Message string
	Fields  map[string]string
	Retry   time.Duration
}

func (e *apiError) Error() string { return e.Code + ": " + e.Message }

func errInvalid(message string, fields map[string]string) *apiError {
	return &apiError{Status: http.StatusBadRequest, Code: "INVALID", Message: message, Fields: fields}
}
func errField(field, message string) *apiError {
	return errInvalid("Some values are not valid.", map[string]string{field: message})
}

var (
	errUnauthenticated = &apiError{Status: http.StatusUnauthorized, Code: "UNAUTHENTICATED", Message: "Sign in again."}
	// Only for whoever proved to hold the key of a device that was removed.
	errDeviceRemoved  = &apiError{Status: http.StatusUnauthorized, Code: "DEVICE_REMOVED", Message: "This device was removed from the server."}
	errBadCredentials = &apiError{Status: http.StatusUnauthorized, Code: "INVALID_CREDENTIALS", Message: "The sign-in details are not correct."}
	errForbidden      = &apiError{Status: http.StatusForbidden, Code: "ACCESS_DENIED", Message: "You do not have access."}
	errMFARequired    = &apiError{Status: http.StatusForbidden, Code: "MFA_REQUIRED", Message: "Verify your identity first."}
	errMFASetup       = &apiError{Status: http.StatusForbidden, Code: "MFA_SETUP_REQUIRED", Message: "Set up two-step sign-in first."}
	errCSRF           = &apiError{Status: http.StatusForbidden, Code: "CSRF", Message: "The request could not be verified. Reload the page."}
	// Not found and not allowed to see are the same answer, so nothing leaks.
	errNotFound = &apiError{Status: http.StatusNotFound, Code: "NOT_FOUND", Message: "Not found."}
)

func errConflict(code, message string) *apiError {
	return &apiError{Status: http.StatusConflict, Code: code, Message: message}
}
func errRateLimited(wait time.Duration) *apiError {
	return &apiError{Status: http.StatusTooManyRequests, Code: "RATE_LIMITED", Message: "Too many attempts. Try again later.", Retry: wait}
}

// ---------------------------------------------------------------- request context

// request is what a handler works with.
type request struct {
	s    *Server
	w    http.ResponseWriter
	r    *http.Request
	id   string
	ip   string
	sess *webSession // set for signed-in routes
	dev  *deviceAuth // set for device-token routes
}

func (q *request) ctx() context.Context { return q.r.Context() }

// decode reads a JSON body into v. Unknown fields and trailing data are errors, so a client
// that sends something the contract does not define finds out at once.
func (q *request) decode(v any) error {
	dec := json.NewDecoder(http.MaxBytesReader(q.w, q.r.Body, maxBodyBytes))
	dec.DisallowUnknownFields()
	if err := dec.Decode(v); err != nil {
		return errInvalid("The request body is not valid.", nil)
	}
	if _, err := dec.Token(); !errors.Is(err, io.EOF) {
		return errInvalid("The request body is not valid.", nil)
	}
	// Who asks was looked up before the body came, and a body can be held back for half a minute.
	if q.sess != nil {
		if live, err := q.signedInNow(q.s.db); err != nil {
			return err
		} else if !live {
			return errUnauthenticated
		}
	}
	return nil
}

func (q *request) json(status int, v any) error {
	q.w.Header().Set("Content-Type", "application/json; charset=utf-8")
	q.w.WriteHeader(status)
	return json.NewEncoder(q.w).Encode(v)
}

func (q *request) noContent() error {
	q.w.WriteHeader(http.StatusNoContent)
	return nil
}

func (q *request) pathID() (uuid.UUID, error) {
	id, err := uuid.Parse(q.r.PathValue("id"))
	if err != nil {
		return uuid.Nil, errNotFound
	}
	return id, nil
}

// page reads the cursor and limit of a list request. The cursor is the id of the last item
// of the previous page.
func (q *request) page() (after uuid.UUID, limit int, err error) {
	limit = 25
	if raw := q.r.URL.Query().Get("limit"); raw != "" {
		if limit, err = strconv.Atoi(raw); err != nil || limit < 1 || limit > 100 {
			return uuid.Nil, 0, errField("limit", "Must be between 1 and 100.")
		}
	}
	if raw := q.r.URL.Query().Get("cursor"); raw != "" {
		if after, err = uuid.Parse(raw); err != nil {
			return uuid.Nil, 0, errField("cursor", "Not a valid cursor.")
		}
	}
	return after, limit, nil
}

// ---------------------------------------------------------------- routing

type access int

const (
	public      access = iota
	anySession         // a session cookie in any state: /me, logout
	mfaPending         // finishing sign-in
	mfaSetup           // setting up TOTP, allowed before the session is fully usable
	signedIn           // a complete session
	deviceToken        // a device bearer token
)

type handler func(*request) error

// Handler returns the server's HTTP handler.
func (s *Server) Handler() http.Handler {
	mux := http.NewServeMux()
	route := func(pattern string, level access, h handler, roles ...string) {
		method, path, _ := strings.Cut(pattern, " ")
		mux.Handle(method+" /api/v1"+path, s.wrap(level, roles, h))
	}

	route("GET /server/info", public, s.serverInfo)
	route("POST /auth/login", public, s.login)
	route("POST /auth/mfa", mfaPending, s.completeMFA)
	route("POST /auth/logout", anySession, s.logout)
	route("GET /me", anySession, s.me)
	route("POST /account/totp/setup", mfaSetup, s.totpSetup)
	route("POST /account/totp/confirm", mfaSetup, s.totpConfirm)
	route("POST /account/password", signedIn, s.changePassword)
	route("PATCH /account", signedIn, s.updateAccount)
	route("PUT /account/picture", signedIn, s.setPicture)
	route("DELETE /account/picture", signedIn, s.deletePicture)
	route("GET /users/{id}/picture", signedIn, s.getPicture)
	route("POST /auth/forgot", public, s.forgotPassword)
	route("POST /auth/reset", public, s.resetPassword)
	route("POST /settings/email/test", signedIn, s.testEmail, "owner")
	route("POST /invitations/accept", public, s.acceptInvitation)
	route("POST /owner-reset", public, s.ownerReset)
	route("POST /auth/step-up", signedIn, s.stepUp)
	route("POST /auth/step-up/passkey/options", signedIn, s.passkeyStepUpOptions)
	route("POST /auth/step-up/passkey", signedIn, s.passkeyStepUp)
	route("POST /auth/passkey/options", public, s.passkeySignInOptions)
	route("POST /auth/passkey", public, s.passkeySignIn)
	route("GET /account/passkeys", signedIn, s.listPasskeys)
	route("POST /account/passkeys/options", signedIn, s.passkeyRegisterOptions)
	route("POST /account/passkeys", signedIn, s.passkeyRegister)
	route("DELETE /account/passkeys/{id}", signedIn, s.deletePasskey)
	route("GET /account/apps", signedIn, s.listApps)
	route("DELETE /account/apps/{id}", signedIn, s.revokeApp)
	route("POST /apps/authorize", signedIn, s.appAuthorize)
	route("POST /apps/token", public, s.appToken)

	route("GET /settings", signedIn, s.getSettings, "owner", "admin")
	route("PUT /settings/{section}", signedIn, s.updateSettings, "owner", "admin")
	route("GET /backups", signedIn, s.listBackups, "owner", "admin")
	route("POST /backups", signedIn, s.createBackup, "owner")
	route("DELETE /backups/{name}", signedIn, s.deleteBackup, "owner", "admin")

	route("GET /users", signedIn, s.listUsers, "owner", "admin")
	route("POST /users", signedIn, s.inviteUser, "owner", "admin")
	route("PATCH /users/{id}", signedIn, s.updateUser, "owner", "admin")
	route("DELETE /users/{id}", signedIn, s.deleteUser, "owner", "admin")
	route("POST /users/{id}/link", signedIn, s.linkForUser, "owner", "admin")

	route("GET /policies", signedIn, s.listPolicies, "owner", "admin")
	route("POST /policies", signedIn, s.createPolicy, "owner", "admin")
	route("PATCH /policies/{id}", signedIn, s.updatePolicy, "owner", "admin")

	route("GET /groups", signedIn, s.listGroups, "owner", "admin")
	route("POST /groups", signedIn, s.createGroup, "owner", "admin")
	route("PATCH /groups/{id}", signedIn, s.updateGroup, "owner", "admin")
	route("DELETE /groups/{id}", signedIn, s.deleteGroup, "owner", "admin")
	route("GET /groups/{id}/members", signedIn, s.listGroupMembers, "owner", "admin")
	route("PUT /groups/{id}/members", signedIn, s.replaceGroupMembers, "owner", "admin")

	route("GET /devices", signedIn, s.listDevices, "owner", "admin", "technician", "viewer")
	route("GET /devices/{id}", signedIn, s.getDevice, "owner", "admin", "technician", "viewer")
	route("PATCH /devices/{id}", signedIn, s.updateDevice, "owner", "admin")
	route("DELETE /devices/{id}", signedIn, s.revokeDevice, "owner", "admin")
	route("POST /enrollments", signedIn, s.createEnrollment, "owner", "admin")

	route("GET /join-requests", signedIn, s.listJoins, "owner", "admin")
	route("POST /join-requests/{id}/accept", signedIn, s.acceptJoin, "owner", "admin")
	route("POST /join-requests/{id}/reject", signedIn, s.rejectJoin, "owner", "admin")

	route("GET /viewer/devices", signedIn, s.listViewers)
	route("POST /viewer/devices", signedIn, s.registerViewer, "owner", "admin", "technician", "viewer")
	route("DELETE /viewer/devices/{id}", signedIn, s.removeViewer)

	route("POST /agent/challenge", public, s.agentChallenge)
	route("POST /agent/enroll", public, s.agentEnroll)
	route("POST /agent/auth", public, s.agentAuth)
	route("POST /agent/join", public, s.agentAskToJoin)
	route("POST /agent/join/{id}", public, s.agentJoinState)
	route("POST /agent/join/{id}/leave", public, s.agentLeaveJoin)
	route("POST /agent/heartbeat", deviceToken, s.agentHeartbeat)
	route("POST /agent/handover", deviceToken, s.agentHandover)
	route("POST /agent/leave", deviceToken, s.agentLeave)

	route("POST /sessions", signedIn, s.requestSession, "owner", "admin", "technician", "viewer")
	route("GET /sessions", signedIn, s.listSessions)
	route("GET /sessions/{id}", signedIn, s.getSession)
	route("POST /sessions/{id}/end", signedIn, s.endSession)

	route("GET /overview", signedIn, s.getOverview)
	route("GET /audit", signedIn, s.listAudit, "owner", "admin", "auditor")
	route("GET /audit/export", signedIn, s.exportAudit, "owner", "admin", "auditor")

	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) { w.Write([]byte("ok\n")) }) //nolint:errcheck
	mux.HandleFunc("GET /readyz", s.ready)
	mux.Handle("GET /ws/v1", s.signalingRoute())
	mux.Handle("GET /ws/v1/tunnel", s.tunnelRoute())
	mux.Handle("/api/", s.wrap(public, nil, func(*request) error { return errNotFound }))
	mux.HandleFunc("/", s.serveConsole)
	return mux
}

// Routes lists every API route as "METHOD /path", for the test that compares them with the
// contract.
func Routes() []string {
	return []string{
		"GET /server/info", "POST /auth/login", "POST /auth/mfa", "POST /auth/logout", "GET /me",
		"POST /account/totp/setup", "POST /account/totp/confirm", "POST /account/password", "PATCH /account", "PUT /account/picture", "DELETE /account/picture", "GET /users/{id}/picture",
		"POST /auth/forgot", "POST /auth/reset", "POST /settings/email/test", "POST /invitations/accept", "POST /owner-reset",
		"POST /auth/step-up", "POST /auth/step-up/passkey/options", "POST /auth/step-up/passkey", "POST /auth/passkey/options", "POST /auth/passkey",
		"GET /account/passkeys", "POST /account/passkeys/options", "POST /account/passkeys", "DELETE /account/passkeys/{id}",
		"GET /account/apps", "DELETE /account/apps/{id}", "POST /apps/authorize", "POST /apps/token",
		"GET /settings", "PUT /settings/{section}", "GET /backups", "POST /backups", "DELETE /backups/{name}",
		"GET /users", "POST /users", "PATCH /users/{id}", "DELETE /users/{id}", "POST /users/{id}/link",
		"GET /policies", "POST /policies", "PATCH /policies/{id}",
		"GET /groups", "POST /groups", "PATCH /groups/{id}", "DELETE /groups/{id}",
		"GET /groups/{id}/members", "PUT /groups/{id}/members",
		"GET /devices", "GET /devices/{id}", "PATCH /devices/{id}", "DELETE /devices/{id}", "POST /enrollments",
		"GET /viewer/devices", "POST /viewer/devices", "DELETE /viewer/devices/{id}",
		"POST /agent/challenge", "POST /agent/enroll", "POST /agent/auth", "POST /agent/join", "POST /agent/join/{id}", "POST /agent/join/{id}/leave",
		"GET /join-requests", "POST /join-requests/{id}/accept", "POST /join-requests/{id}/reject", "POST /agent/heartbeat", "POST /agent/handover", "POST /agent/leave",
		"POST /sessions", "GET /sessions", "GET /sessions/{id}", "POST /sessions/{id}/end",
		"GET /overview", "GET /audit", "GET /audit/export",
		"GET /ws/v1/tunnel", // not under /api/v1
	}
}

func (s *Server) ready(w http.ResponseWriter, r *http.Request) {
	ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
	defer cancel()
	if err := s.db.Ping(ctx); err != nil {
		http.Error(w, "database unavailable", http.StatusServiceUnavailable)
		return
	}
	w.Write([]byte("ready\n")) //nolint:errcheck
}

func setSecurityHeaders(w http.ResponseWriter) {
	h := w.Header()
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("X-Frame-Options", "DENY")
	h.Set("Referrer-Policy", "no-referrer")
	h.Set("Content-Security-Policy", "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")
	h.Set("Cache-Control", "no-store")
}

// wrap turns a handler into an http.Handler: request id, panic recovery, authentication for
// the route's access level, role check, and one place where errors become responses.
func (s *Server) wrap(level access, roles []string, h handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		q := &request{s: s, w: w, r: r, id: uuid.Must(uuid.NewV7()).String()}
		q.ip = s.clientIP(r.RemoteAddr, r.Header.Get("X-Forwarded-For"))
		setSecurityHeaders(w)
		w.Header().Set("X-Request-Id", q.id)

		err := func() (err error) {
			defer func() {
				if p := recover(); p != nil {
					err = fmt.Errorf("panic: %v", p)
				}
			}()
			if err := s.authorize(q, level, roles); err != nil {
				return err
			}
			if key := r.Header.Get("Idempotency-Key"); key != "" && level == signedIn && r.Method == http.MethodPost {
				return s.idempotent(q, key, h)
			}
			return h(q)
		}()
		if err == nil {
			return
		}
		var ae *apiError
		if !errors.As(err, &ae) {
			var tooLarge *http.MaxBytesError
			if errors.As(err, &tooLarge) {
				ae = &apiError{Status: http.StatusRequestEntityTooLarge, Code: "TOO_LARGE", Message: "The request is too large."}
			} else {
				s.log.Error("request failed", "request_id", q.id, "method", r.Method, "path", r.URL.Path, "error", err.Error())
				ae = &apiError{Status: http.StatusInternalServerError, Code: "INTERNAL", Message: "Something went wrong."}
			}
		}
		if ae.Retry > 0 {
			w.Header().Set("Retry-After", strconv.Itoa(int(ae.Retry.Seconds())+1))
		}
		body := map[string]any{"code": ae.Code, "message": ae.Message, "request_id": q.id}
		if len(ae.Fields) > 0 {
			body["fields"] = ae.Fields
		}
		q.json(ae.Status, map[string]any{"error": body}) //nolint:errcheck
	})
}

func (s *Server) authorize(q *request, level access, roles []string) error {
	mutating := q.r.Method != http.MethodGet && q.r.Method != http.MethodHead
	// A browser sends Origin on cross-site requests. If it is there it must be ours; this
	// also covers sign-in, which has no session and so no CSRF token yet.
	if mutating && level != deviceToken && !s.sameOrigin(q.r) {
		return errCSRF
	}
	switch level {
	case public:
		return nil
	case deviceToken:
		dev, err := s.loadDevice(q)
		if err != nil {
			return err
		}
		q.dev = dev
		return nil
	}

	sess, err := s.loadSession(q)
	if err != nil {
		return err
	}
	q.sess = sess
	// An app's token is a header no other site can make a browser send, so it needs no
	// CSRF token of its own.
	if mutating && !sess.Native && !secure.Equal([]byte(q.r.Header.Get("X-CSRF-Token")), []byte(sess.CSRF)) {
		return errCSRF
	}
	switch level {
	case anySession:
		return nil
	case mfaPending:
		if !sess.MFAPending {
			return errConflict("ALREADY_VERIFIED", "This session is already verified.")
		}
		return nil
	}
	if sess.MFAPending {
		return errMFARequired
	}
	if level == mfaSetup {
		return nil
	}
	if sess.setupRequired() {
		return errMFASetup
	}
	if len(roles) > 0 {
		for _, role := range roles {
			if role == sess.User.Role {
				return nil
			}
		}
		return errForbidden
	}
	return nil
}

// sameOrigin accepts a request with no Origin header (not a browser cross-site request) or
// one whose Origin is this server.
func (s *Server) sameOrigin(r *http.Request) bool {
	origin := r.Header.Get("Origin")
	if origin == "" {
		return true
	}
	if s.cfg.PublicURL != "" && origin == s.cfg.PublicURL {
		return true
	}
	u, err := url.Parse(origin)
	return err == nil && u.Host == r.Host
}

// secureRequest reports whether the browser reached us over HTTPS, directly or through a
// proxy. It only decides the cookie's Secure flag, so plain HTTP on a LAN works. The header
// is believed from any peer: a client that fakes it only stops its own browser from sending
// the cookie back.
func (s *Server) secureRequest(q *request) bool {
	return q.r.TLS != nil || strings.EqualFold(q.r.Header.Get("X-Forwarded-Proto"), "https")
}

// ---------------------------------------------------------------- audit

// auditEntry is one line of the audit log. Metadata holds short facts only: never content,
// keys, tokens, codes or passwords.
type auditEntry struct {
	Event      string
	Outcome    string
	ActorID    *uuid.UUID
	ActorName  string
	DeviceID   *uuid.UUID
	DeviceName string
	SessionID  *uuid.UUID
	Metadata   map[string]string
}

// audit writes an entry through q. Passing the transaction that makes the change means the
// change and its audit line are stored together or not at all.
func (s *Server) audit(ctx context.Context, q querier, e auditEntry) error {
	meta := e.Metadata
	if meta == nil {
		meta = map[string]string{}
	}
	raw, err := json.Marshal(meta)
	if err != nil {
		return err
	}
	_, err = q.Exec(ctx, `INSERT INTO audit_events (id, tenant_id, event, outcome, occurred_at, actor_id, actor_name, device_id, device_name, session_id, metadata)
		VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)`,
		uuid.Must(uuid.NewV7()), s.tenantID, e.Event, e.Outcome, s.now(), e.ActorID, e.ActorName, e.DeviceID, e.DeviceName, e.SessionID, raw)
	return err
}

// auditAs fills in the signed-in user as the actor.
func (q *request) auditAs(e auditEntry) auditEntry {
	if q.sess != nil {
		e.ActorID, e.ActorName = &q.sess.User.ID, q.sess.User.Username
	}
	if e.Outcome == "" {
		e.Outcome = "success"
	}
	if e.Metadata == nil {
		e.Metadata = map[string]string{}
	}
	e.Metadata["ip"] = q.ip
	return e
}

// isUnique reports whether err is a unique-index violation.
func isUnique(err error) bool {
	var pgErr *pgconn.PgError
	return errors.As(err, &pgErr) && pgErr.Code == "23505"
}

func isNoRows(err error) bool { return errors.Is(err, pgx.ErrNoRows) }
