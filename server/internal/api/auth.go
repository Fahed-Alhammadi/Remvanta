package api

import (
	"context"
	"net/http"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// user is an account as the API returns it.
type user struct {
	ID           uuid.UUID  `json:"id"`
	Username     string     `json:"username"`
	Email        *string    `json:"email,omitempty"`
	FirstName    string     `json:"first_name,omitempty"`
	LastName     string     `json:"last_name,omitempty"`
	DisplayName  string     `json:"display_name,omitempty"` // the two together
	Picture      *int64     `json:"picture,omitempty"`      // when it was changed, in milliseconds
	Role         string     `json:"role"`
	Status       string     `json:"status"`
	MFAEnabled   bool       `json:"mfa_enabled"`
	CreatedAt    time.Time  `json:"created_at"`
	LastActiveAt *time.Time `json:"last_active_at,omitempty"`
	// Until when the open invitation works. Left out: there is none, as for everybody who accepted theirs.
	InvitedUntil *time.Time `json:"invitation_expires_at,omitempty"`
}

const userColumns = `u.id, u.username, u.email, u.first_name, u.last_name, u.display_name, u.role, u.status, u.totp_secret IS NOT NULL, u.created_at, u.last_active_at,
	(SELECT floor(extract(epoch FROM p.changed_at) * 1000)::bigint FROM user_pictures p WHERE p.user_id = u.id), u.invite_expires_at`

func scanUser(row pgx.Row, extra ...any) (user, error) {
	var u user
	dest := append([]any{&u.ID, &u.Username, &u.Email, &u.FirstName, &u.LastName, &u.DisplayName, &u.Role, &u.Status, &u.MFAEnabled, &u.CreatedAt, &u.LastActiveAt, &u.Picture, &u.InvitedUntil}, extra...)
	return u, row.Scan(dest...)
}

// webSession is a browser session and the user it belongs to.
type webSession struct {
	ID         uuid.UUID
	CSRF       string
	MFAPending bool
	User       user
	// VerifiedAt is when the person last proved who they are. Native is a desktop app's
	// token instead of a browser cookie; its ID is the token family.
	VerifiedAt *time.Time
	Native     bool
}

// mfaRequiredFor says which roles must use two-step sign-in. Owners and admins can change
// who may reach which computer, so for them it is not optional.
func mfaRequiredFor(role string) bool { return role == "owner" || role == "admin" }

func (w *webSession) setupRequired() bool { return mfaRequiredFor(w.User.Role) && !w.User.MFAEnabled }

func (w *webSession) state() map[string]any {
	status := "authenticated"
	switch {
	case w.MFAPending:
		status = "mfa_required"
	case w.setupRequired():
		status = "mfa_setup_required"
	}
	out := map[string]any{"status": status, "csrf_token": w.CSRF}
	if !w.MFAPending {
		out["user"] = w.User
	}
	if w.VerifiedAt != nil {
		out["verified_at"] = *w.VerifiedAt
	}
	return out
}

// loadSession finds the session for the request's cookie. Expired, revoked and disabled
// all give the same answer.
func (s *Server) loadSession(q *request) (*webSession, error) {
	if token := q.r.Header.Get(accessHeader); token != "" {
		return s.loadAppSession(q, token)
	}
	cookie, err := q.r.Cookie(cookieName)
	if err != nil || cookie.Value == "" {
		return nil, errUnauthenticated
	}
	now, st := s.now(), s.set()
	var sess webSession
	sess.User, err = scanUser(s.db.QueryRow(q.ctx(), `SELECT `+userColumns+`, w.id, w.csrf_token, w.mfa_pending, w.verified_at
		FROM web_sessions w JOIN users u ON u.id = w.user_id
		WHERE w.token_hash = $1 AND w.revoked_at IS NULL AND w.expires_at > $2 AND w.created_at > $4
		  AND (CASE WHEN w.mfa_pending THEN w.idle_expires_at > $2 ELSE w.last_seen_at > $5 END)
		  AND u.status = 'active' AND u.tenant_id = $3`, secure.HashToken(cookie.Value), now, s.tenantID,
		// The limits are the settings in force now, so shortening them reaches sessions
		// that already exist.
		now.Add(-st.sessionMax()), now.Add(-st.sessionIdle())),
		&sess.ID, &sess.CSRF, &sess.MFAPending, &sess.VerifiedAt)
	if isNoRows(err) {
		return nil, errUnauthenticated
	} else if err != nil {
		return nil, err
	}
	if !sess.MFAPending {
		// Slide the idle timeout. Best effort: a failure here must not fail the request.
		s.db.Exec(q.ctx(), `UPDATE web_sessions SET last_seen_at=$2, idle_expires_at=$3 WHERE id=$1 AND last_seen_at < $4`, //nolint:errcheck
			sess.ID, now, now.Add(st.sessionIdle()), now.Add(-30*time.Second))
	}
	return &sess, nil
}

func (s *Server) setCookie(q *request, token string, maxAge time.Duration) {
	http.SetCookie(q.w, &http.Cookie{
		Name: cookieName, Value: token, Path: "/", HttpOnly: true, SameSite: http.SameSiteLaxMode,
		Secure: s.secureRequest(q), MaxAge: int(maxAge.Seconds()),
	})
}

func (s *Server) serverInfo(q *request) error {
	var users int
	var org string
	if err := s.db.QueryRow(q.ctx(), `SELECT (SELECT count(*) FROM users WHERE tenant_id=$1), name FROM tenants WHERE id=$1`, s.tenantID).Scan(&users, &org); err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{
		"name": "Remvanta", "version": Version, "app_version": AppVersion, "organization": org,
		"protocol": protocolVersion, "min_supported_protocol": minProtocolVersion, "setup_complete": users > 0, "sends_email": s.set().Email.on(),
		"signing_key": secure.Encode(s.publicSigningKey()),
	})
}

func (s *Server) login(q *request) error {
	var body struct {
		Identifier string `json:"identifier"`
		Password   string `json:"password"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	identifier := strings.ToLower(strings.TrimSpace(body.Identifier))
	if identifier == "" || len(identifier) > 254 || body.Password == "" || len(body.Password) > 1024 {
		return errBadCredentials
	}
	now := s.now()
	ipKey, idKey := "login-ip:"+q.ip, "login-id:"+identifier
	for _, key := range []string{ipKey, idKey} {
		if wait, blocked := s.limiter.blocked(key, now); blocked {
			return errRateLimited(wait)
		}
	}

	var hash *string
	u, err := scanUser(s.db.QueryRow(q.ctx(), `SELECT `+userColumns+`, u.password_hash FROM users u
		WHERE u.tenant_id=$1 AND (u.username=$2 OR lower(u.email)=$2) AND u.status='active'`, s.tenantID, identifier), &hash)
	if err != nil && !isNoRows(err) {
		return err
	}
	known := err == nil && hash != nil
	candidate := s.dummyHash
	if known {
		candidate = *hash
	}
	// Always one Argon2 run, whether or not the user exists.
	if ok := secure.VerifyPassword(body.Password, candidate); !ok || !known {
		s.limiter.fail(ipKey, now)
		s.limiter.fail(idKey, now)
		entry := auditEntry{Event: "auth.login", Outcome: "failure", Metadata: map[string]string{"ip": q.ip}}
		if known {
			entry.ActorID, entry.ActorName = &u.ID, u.Username
		}
		if err := s.audit(q.ctx(), s.db, entry); err != nil {
			return err
		}
		return errBadCredentials
	}
	s.limiter.reset(idKey)

	token := secure.NewToken()
	sess := webSession{ID: uuid.Must(uuid.NewV7()), CSRF: secure.NewToken(), MFAPending: u.MFAEnabled, User: u}
	st := s.set()
	idle := st.sessionIdle()
	var verified *time.Time
	if sess.MFAPending {
		idle = mfaPendingTTL
	} else {
		verified = &now
	}
	sess.VerifiedAt = verified
	err = s.tx(q.ctx(), func(tx pgx.Tx) error {
		// Checking the password took a while. If it was changed meanwhile, the sign-ins made
		// with the old one were just ended, and this must not become one more.
		var current *string
		if err := tx.QueryRow(q.ctx(), `SELECT password_hash FROM users WHERE id=$1 FOR UPDATE`, u.ID).Scan(&current); err != nil {
			return err
		}
		if current == nil || *current != *hash {
			return errBadCredentials
		}
		if _, err := tx.Exec(q.ctx(), `INSERT INTO web_sessions (id, user_id, token_hash, csrf_token, mfa_pending, created_at, last_seen_at, idle_expires_at, expires_at, ip, user_agent, verified_at)
			VALUES ($1,$2,$3,$4,$5,$6,$6,$7,$8,$9,$10,$11)`, sess.ID, u.ID, secure.HashToken(token), sess.CSRF, sess.MFAPending,
			now, now.Add(idle), now.Add(st.sessionMax()), q.ip, truncate(q.r.UserAgent(), 256), verified); err != nil {
			return err
		}
		if sess.MFAPending {
			return nil // the sign-in is audited when the second step succeeds or fails
		}
		return s.finishLogin(q.ctx(), tx, &sess, q.ip, "password")
	})
	if err != nil {
		return err
	}
	s.setCookie(q, token, st.sessionMax())
	return q.json(http.StatusOK, sess.state())
}

func (s *Server) finishLogin(ctx context.Context, tx pgx.Tx, sess *webSession, ip, method string) error {
	if _, err := tx.Exec(ctx, `UPDATE users SET last_active_at=$2 WHERE id=$1`, sess.User.ID, s.now()); err != nil {
		return err
	}
	return s.audit(ctx, tx, auditEntry{Event: "auth.login", Outcome: "success", ActorID: &sess.User.ID, ActorName: sess.User.Username,
		Metadata: map[string]string{"ip": ip, "method": method}})
}

func (s *Server) completeMFA(q *request) error {
	var body struct {
		Code         string `json:"code"`
		RecoveryCode string `json:"recovery_code"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if (body.Code == "") == (body.RecoveryCode == "") {
		return errInvalid("Send a code or a recovery code.", nil)
	}
	sess, now := q.sess, s.now()
	// Wrong codes count per account across sign-ins. Without this, someone who has the
	// password could sign in again and again and try five new codes each time.
	mfaKey := "mfa:" + sess.User.ID.String()
	if wait, blocked := s.limiter.blocked(mfaKey, now); blocked {
		return errRateLimited(wait)
	}
	method, ok := "totp", false
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		var err error
		if method, ok, err = s.checkSecondFactor(q.ctx(), tx, sess.User.ID, body.Code, body.RecoveryCode, now); err != nil {
			return err
		}
		if !ok {
			s.limiter.fail(mfaKey, now)
			// Five wrong codes end the half-finished session: the password must be given again.
			if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET mfa_failures = mfa_failures + 1,
				revoked_at = CASE WHEN mfa_failures + 1 >= 5 THEN $2 ELSE revoked_at END WHERE id=$1`, sess.ID, now); err != nil {
				return err
			}
			return s.audit(q.ctx(), tx, auditEntry{Event: "auth.mfa", Outcome: "failure", ActorID: &sess.User.ID, ActorName: sess.User.Username,
				Metadata: map[string]string{"ip": q.ip, "method": method}})
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET mfa_pending=false, last_seen_at=$2, idle_expires_at=$3, verified_at=$2 WHERE id=$1`,
			sess.ID, now, now.Add(s.set().sessionIdle())); err != nil {
			return err
		}
		sess.MFAPending, sess.VerifiedAt = false, &now
		return s.finishLogin(q.ctx(), tx, sess, q.ip, method)
	})
	if err != nil {
		return err
	}
	if ok {
		s.limiter.reset(mfaKey)
	}
	if !ok {
		return errBadCredentials
	}
	return q.json(http.StatusOK, sess.state())
}

func (s *Server) logout(q *request) error {
	if q.sess.Native {
		return errInvalid("An app signs out with DELETE /account/apps/current.", nil)
	}
	if _, err := s.db.Exec(q.ctx(), `UPDATE web_sessions SET revoked_at=$2 WHERE id=$1`, q.sess.ID, s.now()); err != nil {
		return err
	}
	s.setCookie(q, "", -time.Second)
	return q.noContent()
}

func (s *Server) me(q *request) error { return q.json(http.StatusOK, q.sess.state()) }

// totpSetup stores a new secret as pending. The old one, if any, keeps working until the
// new one is confirmed, so an abandoned setup changes nothing.
func (s *Server) totpSetup(q *request) error {
	// Replacing a working second step is a change someone with a stolen session would make.
	if q.sess.User.MFAEnabled {
		if err := q.requireRecent(); err != nil {
			return err
		}
	}
	secret := secure.NewTOTPSecret()
	if _, err := s.db.Exec(q.ctx(), `UPDATE users SET totp_pending_secret=$2, updated_at=$3 WHERE id=$1`,
		q.sess.User.ID, s.sealer.Seal("totp", []byte(secret)), s.now()); err != nil {
		return err
	}
	var org string
	if err := s.db.QueryRow(q.ctx(), `SELECT name FROM tenants WHERE id=$1`, s.tenantID).Scan(&org); err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"secret": secret, "otpauth_url": secure.TOTPURL("Remvanta "+org, q.sess.User.Username, secret)})
}

func (s *Server) totpConfirm(q *request) error {
	var body struct {
		Code string `json:"code"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	now := s.now()
	var codes []string
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		var sealed []byte
		if err := tx.QueryRow(q.ctx(), `SELECT totp_pending_secret FROM users WHERE id=$1 FOR UPDATE`, q.sess.User.ID).Scan(&sealed); err != nil {
			return err
		}
		if sealed == nil {
			return errConflict("NO_PENDING_SETUP", "Start the setup again.")
		}
		secret, err := s.sealer.Open("totp", sealed)
		if err != nil {
			return err
		}
		step, ok := secure.VerifyTOTP(string(secret), body.Code, now, 0)
		if !ok {
			return errField("code", "That code is not correct.")
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE users SET totp_secret=totp_pending_secret, totp_pending_secret=NULL, totp_last_step=$2, updated_at=$3 WHERE id=$1`,
			q.sess.User.ID, step, now); err != nil {
			return err
		}
		// New recovery codes replace any old ones.
		if _, err := tx.Exec(q.ctx(), `DELETE FROM recovery_codes WHERE user_id=$1`, q.sess.User.ID); err != nil {
			return err
		}
		for range 10 {
			code := secure.NewCode()
			codes = append(codes, code)
			if _, err := tx.Exec(q.ctx(), `INSERT INTO recovery_codes (id, user_id, code_hash) VALUES ($1,$2,$3)`,
				uuid.Must(uuid.NewV7()), q.sess.User.ID, secure.HashToken(secure.NormalizeCode(code))); err != nil {
				return err
			}
		}
		// Every other session of this user ends: they were made before two-step sign-in.
		if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET revoked_at=$3 WHERE user_id=$1 AND id<>$2 AND revoked_at IS NULL`,
			q.sess.User.ID, q.sess.ID, now); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "account.mfa_enabled"}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"recovery_codes": codes})
}

func (s *Server) changePassword(q *request) error {
	var body struct {
		Current string `json:"current_password"`
		New     string `json:"new_password"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if err := checkNewPassword(body.New); err != nil {
		return err
	}
	var hash *string
	if err := s.db.QueryRow(q.ctx(), `SELECT password_hash FROM users WHERE id=$1`, q.sess.User.ID).Scan(&hash); err != nil {
		return err
	}
	if hash == nil || !secure.VerifyPassword(body.Current, *hash) {
		return errField("current_password", "That password is not correct.")
	}
	newHash := secure.HashPassword(body.New, s.cfg.PasswordParams)
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		// Only in place of the password that was checked above.
		tag, err := tx.Exec(q.ctx(), `UPDATE users SET password_hash=$2, updated_at=$3 WHERE id=$1 AND password_hash=$4`, q.sess.User.ID, newHash, s.now(), *hash)
		if err != nil {
			return err
		} else if tag.RowsAffected() == 0 {
			return errField("current_password", "That password is not correct.")
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET revoked_at=$3 WHERE user_id=$1 AND id<>$2 AND revoked_at IS NULL`,
			q.sess.User.ID, q.sess.ID, s.now()); err != nil {
			return err
		}
		if err := s.revokeAppTokens(q.ctx(), tx, q.sess.User.ID); err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `DELETE FROM password_resets WHERE user_id=$1`, q.sess.User.ID); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "account.password_changed"}))
	}); err != nil {
		return err
	}
	return q.noContent()
}

func checkNewPassword(password string) error {
	if len(password) < minPasswordLength || len(password) > 1024 {
		return errField("new_password", "Use at least 12 characters.")
	}
	return nil
}

func truncate(s string, n int) string {
	if len(s) > n {
		return s[:n]
	}
	return s
}
