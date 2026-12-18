package api

import (
	"bytes"
	"context"
	"crypto/sha256"
	"io"
	"net/http"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// ---------------------------------------------------------------- step-up

var errStepUp = &apiError{Status: http.StatusForbidden, Code: "STEP_UP_REQUIRED", Message: "Confirm it is you first."}

// requireRecent refuses unless the person proved who they are a short while ago, at sign-in
// or with POST /auth/step-up. Actions that are hard to undo call it. A desktop app's token
// never passes: those actions belong in the console.
func (q *request) requireRecent() error {
	sess := q.sess
	if sess == nil || sess.Native || sess.VerifiedAt == nil || q.s.now().Sub(*sess.VerifiedAt) > q.s.set().stepUp() {
		return errStepUp
	}
	return nil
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
		entry := q.auditAs(auditEntry{Event: "auth.step_up", Outcome: "failure"})
		entry.Metadata["method"] = method
		if ok {
			entry.Outcome = "success"
			if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET verified_at=$2 WHERE id=$1`, sess.ID, now); err != nil {
				return err
			}
		}
		return s.audit(q.ctx(), tx, entry)
	})
	if err != nil {
		return err
	}
	if !ok {
		s.limiter.fail(key, now)
		return errBadCredentials
	}
	s.limiter.reset(key)
	return q.json(http.StatusOK, map[string]any{"verified_until": now.Add(s.set().stepUp())})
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
