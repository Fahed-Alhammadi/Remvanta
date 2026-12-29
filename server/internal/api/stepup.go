package api

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/json"
	"io"
	"net/http"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// ---------------------------------------------------------------- step-up

var errStepUp = &apiError{Status: http.StatusForbidden, Code: "STEP_UP_REQUIRED", Message: "Confirm it is you first."}

// requireRecent refuses unless the person proved who they are a short while ago, at sign-in
// or with one of the /auth/step-up calls. Actions that are hard to undo call it. A desktop
// app's token never passes: those actions belong in the console.
func (q *request) requireRecent() error {
	sess := q.sess
	if sess == nil || sess.Native || sess.VerifiedAt == nil || q.s.now().Sub(*sess.VerifiedAt) > q.s.set().stepUp() {
		return errStepUp
	}
	return nil
}

// stillSignedIn locks the person's row and refuses when this sign-in was ended after the
// request began, by an owner's reset for example. What outlives a sign-in (a password, a
// passkey, a code for an app) is stored only after this, in the same transaction: a reset
// that comes later waits for the lock and then ends that too.
func (q *request) stillSignedIn(tx pgx.Tx) error {
	if _, err := tx.Exec(q.ctx(), `SELECT 1 FROM users WHERE id=$1 FOR UPDATE`, q.sess.User.ID); err != nil {
		return err
	}
	// A statement of its own, so that it sees what was committed while the lock was awaited.
	if live, err := q.signedInNow(tx); err != nil {
		return err
	} else if !live {
		return errUnauthenticated
	}
	return nil
}

// signedInNow looks again whether this sign-in is still good.
func (q *request) signedInNow(db querier) (ok bool, err error) {
	live := `SELECT EXISTS (SELECT 1 FROM web_sessions WHERE id=$1 AND revoked_at IS NULL)`
	if q.sess.Native {
		live = `SELECT EXISTS (SELECT 1 FROM app_tokens WHERE family_id=$1 AND revoked_at IS NULL)`
	}
	err = db.QueryRow(q.ctx(), live, q.sess.ID).Scan(&ok)
	return ok, err
}

// checkSecondFactor verifies a TOTP code or spends a recovery code. It must run in a
// transaction: the user row is locked so two requests cannot both use one code.
func (s *Server) checkSecondFactor(ctx context.Context, tx pgx.Tx, userID uuid.UUID, code, recovery string, now time.Time) (method string, ok bool, err error) {
	var sealed []byte
	var lastStep int64
	if err := tx.QueryRow(ctx, `SELECT totp_secret, totp_last_step FROM users WHERE id=$1 FOR UPDATE`, userID).Scan(&sealed, &lastStep); err != nil {
		return "", false, err
	}
	if code != "" {
		if sealed == nil {
			return "totp", false, nil
		}
		secret, err := s.sealer.Open("totp", sealed)
		if err != nil {
			return "totp", false, err
		}
		step, ok := secure.VerifyTOTP(string(secret), code, now, lastStep)
		if ok {
			_, err = tx.Exec(ctx, `UPDATE users SET totp_last_step=$2 WHERE id=$1`, userID, step)
		}
		return "totp", ok, err
	}
	tag, err := tx.Exec(ctx, `UPDATE recovery_codes SET used_at=$3 WHERE user_id=$1 AND code_hash=$2 AND used_at IS NULL`,
		userID, secure.HashToken(secure.NormalizeCode(recovery)), now)
	return "recovery_code", err == nil && tag.RowsAffected() == 1, err
}

// stepUp proves again who is signed in: with a code when the account has two-step sign-in,
// with the password when it does not.
func (s *Server) stepUp(q *request) error {
	var body struct {
		Code         string `json:"code"`
		RecoveryCode string `json:"recovery_code"`
		Password     string `json:"password"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	sess, now := q.sess, s.now()
	if sess.Native {
		return errForbidden
	}
	if sess.User.MFAEnabled {
		if body.Password != "" || (body.Code == "") == (body.RecoveryCode == "") {
			return errInvalid("Send a code or a recovery code.", nil)
		}
	} else if body.Password == "" || body.Code != "" || body.RecoveryCode != "" {
		return errInvalid("Send your password.", nil)
	}
	key := "step-up:" + sess.User.ID.String()
	if wait, blocked := s.limiter.blocked(key, now); blocked {
		return errRateLimited(wait)
	}
	method, ok := "password", false
	var hash *string
	if !sess.User.MFAEnabled {
		if err := s.db.QueryRow(q.ctx(), `SELECT password_hash FROM users WHERE id=$1`, sess.User.ID).Scan(&hash); err != nil {
			return err
		}
		ok = hash != nil && secure.VerifyPassword(body.Password, *hash)
	}
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if sess.User.MFAEnabled {
			var err error
			if method, ok, err = s.checkSecondFactor(q.ctx(), tx, sess.User.ID, body.Code, body.RecoveryCode, now); err != nil {
				return err
			}
		}
		return s.recordStepUp(q, tx, method, ok, now)
	})
	if err != nil {
		return err
	}
	return s.answerStepUp(q, key, ok, now)
}

// recordStepUp stores the outcome of a step-up: the audit line, and the time of the proof when
// it was one.
func (s *Server) recordStepUp(q *request, tx pgx.Tx, method string, ok bool, now time.Time) error {
	entry := q.auditAs(auditEntry{Event: "auth.step_up", Outcome: "failure"})
	entry.Metadata["method"] = method
	if ok {
		entry.Outcome = "success"
		if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET verified_at=$2 WHERE id=$1`, q.sess.ID, now); err != nil {
			return err
		}
	}
	return s.audit(q.ctx(), tx, entry)
}

// answerStepUp counts a failure and gives the answer, after the commit.
func (s *Server) answerStepUp(q *request, key string, ok bool, now time.Time) error {
	if !ok {
		s.limiter.fail(key, now)
		return errBadCredentials
	}
	s.limiter.reset(key)
	return q.json(http.StatusOK, map[string]any{"verified_until": now.Add(s.set().stepUp())})
}

// passkeyStepUpOptions starts the same proof with one of the person's passkeys.
func (s *Server) passkeyStepUpOptions(q *request) error {
	sess := q.sess
	if sess.Native {
		return errForbidden
	}
	credentials, err := s.credentials(s.db, q, sess.User.ID)
	if err != nil {
		return err
	}
	if len(credentials) == 0 {
		return errConflict("NO_PASSKEY", "You have no passkey yet.")
	}
	wa, err := s.relyingParty(q)
	if err != nil {
		return err
	}
	options, data, err := wa.BeginLogin(passkeyUser{user: sess.User, credentials: credentials}, webauthn.WithUserVerification(protocol.VerificationRequired))
	if err != nil {
		return err
	}
	id, err := s.saveCeremony(q, "step_up", &sess.User.ID, &sess.ID, data)
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"ceremony_id": id, "options": options.Response})
}

// passkeyStepUp finishes it. The ceremony must have been started in this very sign-in. It
// shares the limit on wrong codes, so a passkey gives nobody more tries.
func (s *Server) passkeyStepUp(q *request) error {
	var body struct {
		CeremonyID string          `json:"ceremony_id"`
		Credential json.RawMessage `json:"credential"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	sess, now := q.sess, s.now()
	if sess.Native {
		return errForbidden
	}
	key := "step-up:" + sess.User.ID.String()
	if wait, blocked := s.limiter.blocked(key, now); blocked {
		return errRateLimited(wait)
	}
	wa, err := s.relyingParty(q)
	if err != nil {
		return err
	}
	data, err := s.takeCeremony(q, body.CeremonyID, "step_up", &sess.User.ID, &sess.ID)
	if err != nil {
		return err
	}
	credentials, err := s.credentials(s.db, q, sess.User.ID)
	if err != nil {
		return err
	}
	var credential *webauthn.Credential
	reason := "unreadable"
	if parsed, err := protocol.ParseCredentialRequestResponseBody(bytes.NewReader(body.Credential)); err == nil {
		credential, err = wa.ValidateLogin(passkeyUser{user: sess.User, credentials: credentials}, data, parsed)
		reason = refusedAssertion(credential, err)
	}
	err = s.tx(q.ctx(), func(tx pgx.Tx) error {
		if reason == "" {
			saved, err := savePasskeyUse(q.ctx(), tx, sess.User.ID, credential, now)
			if err != nil {
				return err
			} else if !saved {
				reason = "the passkey was removed"
			}
		}
		return s.recordStepUp(q, tx, "passkey", reason == "", now)
	})
	if err != nil {
		return err
	}
	if reason != "" {
		s.log.Info("passkey step-up refused", "request_id", q.id, "reason", reason)
	}
	return s.answerStepUp(q, key, reason == "", now)
}

// ---------------------------------------------------------------- idempotency keys

// recorder holds a handler's answer back, so it can be stored before it is sent.
type recorder struct {
	http.ResponseWriter
	status int
	body   bytes.Buffer
}

func (r *recorder) WriteHeader(status int) { r.status = status }
func (r *recorder) Write(p []byte) (int, error) {
	if r.status == 0 {
		r.status = http.StatusOK
	}
	return r.body.Write(p)
}

const idempotencyStale = time.Minute

// idempotent runs a creation call at most once per Idempotency-Key and user. A repeat with
// the same key and the same request gets the first answer again; the same key with a
// different request is refused. Failed calls are not remembered, so they can be retried.
func (s *Server) idempotent(q *request, key string, h handler) error {
	if len(key) > 128 {
		return errInvalid("Idempotency-Key is too long.", nil)
	}
	for _, c := range key {
		if c < 0x21 || c > 0x7e {
			return errInvalid("Idempotency-Key must be printable characters without spaces.", nil)
		}
	}
	raw, err := io.ReadAll(http.MaxBytesReader(q.w, q.r.Body, maxBodyBytes))
	if err != nil {
		return err
	}
	q.r.Body = io.NopCloser(bytes.NewReader(raw))
	sum := sha256.New()
	sum.Write([]byte(q.r.Method + " " + q.r.URL.Path + "\n"))
	sum.Write(raw)
	hash, user, now := sum.Sum(nil), q.sess.User.ID, s.now()

	for attempt := 0; ; attempt++ {
		tag, err := s.db.Exec(q.ctx(), `INSERT INTO idempotency_keys (user_id, key, request_hash, created_at) VALUES ($1,$2,$3,$4)
			ON CONFLICT DO NOTHING`, user, key, hash, now)
		if err != nil {
			return err
		}
		if tag.RowsAffected() == 1 {
			break
		}
		var stored []byte
		var status *int
		var sealed []byte
		var etag string
		var created time.Time
		err = s.db.QueryRow(q.ctx(), `SELECT request_hash, status, response, etag, created_at FROM idempotency_keys WHERE user_id=$1 AND key=$2`,
			user, key).Scan(&stored, &status, &sealed, &etag, &created)
		if isNoRows(err) && attempt == 0 {
			continue // the first call failed and released the key just now
		} else if err != nil {
			return err
		}
		if !bytes.Equal(stored, hash) {
			return &apiError{Status: http.StatusUnprocessableEntity, Code: "IDEMPOTENCY_KEY_REUSED", Message: "This Idempotency-Key was used for a different request."}
		}
		if status == nil {
			// The first call is still running, or the server stopped in the middle of it.
			if now.Sub(created) > idempotencyStale && attempt == 0 {
				if _, err := s.db.Exec(q.ctx(), `DELETE FROM idempotency_keys WHERE user_id=$1 AND key=$2 AND status IS NULL`, user, key); err != nil {
					return err
				}
				continue
			}
			return errConflict("IDEMPOTENCY_IN_PROGRESS", "The first request with this key is still running.")
		}
		body, err := s.sealer.Open("idempotency", sealed)
		if err != nil {
			return err
		}
		if etag != "" {
			q.w.Header().Set("ETag", etag)
		}
		q.w.Header().Set("Idempotency-Replayed", "true")
		q.w.Header().Set("Content-Type", "application/json; charset=utf-8")
		q.w.WriteHeader(*status)
		_, err = q.w.Write(body)
		return err
	}

	real := q.w
	rec := &recorder{ResponseWriter: real}
	q.w = rec
	err = func() (err error) {
		defer func() {
			if p := recover(); p != nil {
				err = &apiError{Status: http.StatusInternalServerError, Code: "INTERNAL", Message: "Something went wrong."}
				s.log.Error("request panicked", "request_id", q.id, "panic", p)
			}
		}()
		return h(q)
	}()
	q.w = real
	release := context.WithoutCancel(q.ctx())
	if err != nil || rec.status >= 400 {
		s.db.Exec(release, `DELETE FROM idempotency_keys WHERE user_id=$1 AND key=$2`, user, key) //nolint:errcheck
		if err != nil {
			return err
		}
	} else if _, err := s.db.Exec(release, `UPDATE idempotency_keys SET status=$3, response=$4, etag=$5 WHERE user_id=$1 AND key=$2`,
		user, key, rec.status, s.sealer.Seal("idempotency", rec.body.Bytes()), real.Header().Get("ETag")); err != nil {
		return err
	}
	if rec.status == 0 {
		rec.status = http.StatusOK
	}
	real.WriteHeader(rec.status)
	_, err = real.Write(rec.body.Bytes())
	return err
}
