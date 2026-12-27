package api

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// The way back in for an owner who lost the password or the second step. `remvanta
// reset-owner`, run on the server itself, prints a link that works once. Everything happens
// when the link is used: the command is a second process and could not end what runs in the
// server, and running it by mistake must not lock anyone out.

const ownerResetTTL = 15 * time.Minute

// OwnerResetLink stores a new link for an owner and gives its token. Without a name it takes
// the one owner there is. An earlier link of that owner stops working.
func OwnerResetLink(ctx context.Context, dbURL, username string, now time.Time) (token, owner string, expires time.Time, err error) {
	conn, err := pgx.Connect(ctx, dbURL)
	if err != nil {
		return "", "", expires, fmt.Errorf("database: %w", err)
	}
	defer conn.Close(context.WithoutCancel(ctx)) //nolint:errcheck
	tx, err := conn.Begin(ctx)
	if err != nil {
		return "", "", expires, err
	}
	defer tx.Rollback(context.WithoutCancel(ctx)) //nolint:errcheck

	type candidate struct {
		id, tenant   uuid.UUID
		name, status string
	}
	rows, err := tx.Query(ctx, `SELECT id, tenant_id, username, status FROM users WHERE role='owner' ORDER BY username`)
	if err != nil {
		return "", "", expires, err
	}
	owners, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (candidate, error) {
		var c candidate
		return c, row.Scan(&c.id, &c.tenant, &c.name, &c.status)
	})
	if err != nil {
		return "", "", expires, err
	}
	if len(owners) == 0 {
		return "", "", expires, errors.New("this server has no owner yet: set REMVANTA_ADMIN_USERNAME and REMVANTA_ADMIN_PASSWORD and restart it")
	}
	username = strings.ToLower(strings.TrimSpace(username))
	var chosen *candidate
	names := make([]string, len(owners))
	for i, o := range owners {
		names[i] = o.name
		if o.status != "active" {
			names[i] += " (" + o.status + ")"
		}
		if o.name == username || username == "" && len(owners) == 1 {
			chosen = &owners[i]
		}
	}
	if chosen == nil && username == "" {
		return "", "", expires, fmt.Errorf("this server has several owners, so say which one: %s", strings.Join(names, ", "))
	} else if chosen == nil {
		return "", "", expires, fmt.Errorf("there is no owner named %q. Owners: %s", username, strings.Join(names, ", "))
	}

	token, expires = secure.NewToken(), now.Add(ownerResetTTL)
	if _, err := tx.Exec(ctx, `INSERT INTO owner_resets (user_id, token_hash, expires_at) VALUES ($1,$2,$3)
		ON CONFLICT (user_id) DO UPDATE SET token_hash=EXCLUDED.token_hash, expires_at=EXCLUDED.expires_at`,
		chosen.id, secure.HashToken(token), expires); err != nil {
		return "", "", expires, err
	}
	// Only what audit() needs. New() would do everything a starting server does.
	s := &Server{tenantID: chosen.tenant, now: func() time.Time { return now }}
	if err := s.audit(ctx, tx, auditEntry{Event: "owner.reset_link", Outcome: "success", ActorName: "server",
		Metadata: map[string]string{"user": chosen.name}}); err != nil {
		return "", "", expires, err
	}
	return token, chosen.name, expires, tx.Commit(ctx)
}

var errResetInvalid = &apiError{Status: http.StatusBadRequest, Code: "RESET_INVALID", Message: "This link is not valid or has expired."}

// ownerReset is public: the token is the proof. It ends everything the owner's old sign-in
// could still be used for and sets the new password. It signs nobody in: the owner does that
// next and is then made to set up a new second step.
func (s *Server) ownerReset(q *request) error {
	var body struct {
		Token    string `json:"token"`
		Password string `json:"password"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if len(body.Password) < minPasswordLength || len(body.Password) > 1024 {
		return errField("password", "Use at least 12 characters.")
	}
	now, key := s.now(), "reset-ip:"+q.ip
	token := secure.HashToken(body.Token)
	// Looked at before the password is hashed: hashing takes memory and time, and anyone can
	// send a wrong token.
	var known bool
	if err := s.db.QueryRow(q.ctx(), `SELECT EXISTS (SELECT 1 FROM owner_resets WHERE token_hash=$1 AND expires_at > $2)`, token, now).Scan(&known); err != nil {
		return err
	}
	if !known {
		// Only wrong tokens are limited. Behind a proxy that is not trusted everybody has one address, and a
		// stranger's tries must not keep the owner out.
		if wait, blocked := s.limiter.blocked(key, now); blocked {
			return errRateLimited(wait)
		}
		s.limiter.fail(key, now)
		return errResetInvalid
	}
	hash := secure.HashPassword(body.Password, s.cfg.PasswordParams)

	var owner user
	var browsers []uuid.UUID
	err := s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		// Deleting the row is what makes the link work once.
		var id uuid.UUID
		err := tx.QueryRow(q.ctx(), `DELETE FROM owner_resets WHERE token_hash=$1 AND expires_at > $2 RETURNING user_id`, token, now).Scan(&id)
		if isNoRows(err) {
			return errResetInvalid
		} else if err != nil {
			return err
		}
		// This lock also waits for whatever is just being stored for this person, a new app
		// token for example, so that what follows reaches it.
		owner, err = scanUser(tx.QueryRow(q.ctx(), `SELECT `+userColumns+` FROM users u WHERE u.id=$1 AND u.tenant_id=$2 AND u.role='owner' FOR UPDATE`, id, s.tenantID))
		if isNoRows(err) {
			return errResetInvalid // no longer an owner
		} else if err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE users SET password_hash=$2, totp_secret=NULL, totp_pending_secret=NULL, totp_last_step=0,
			invite_token_hash=NULL, invite_expires_at=NULL, status='active', updated_at=$3 WHERE id=$1`, id, hash, now); err != nil {
			return err
		}
		for _, sql := range []string{
			`DELETE FROM recovery_codes WHERE user_id=$1`,
			`DELETE FROM passkeys WHERE user_id=$1`,
			`DELETE FROM password_resets WHERE user_id=$1`,
			`DELETE FROM webauthn_ceremonies WHERE user_id=$1`,
			`DELETE FROM app_codes WHERE user_id=$1`,
			`DELETE FROM enrollment_tokens WHERE issued_by=$1 AND used_at IS NULL`,
		} {
			if _, err := tx.Exec(q.ctx(), sql, id); err != nil {
				return err
			}
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET revoked_at=$2 WHERE user_id=$1 AND revoked_at IS NULL`, id, now); err != nil {
			return err
		}
		if err := s.revokeAppTokens(q.ctx(), tx, id); err != nil {
			return err
		}
		// Their browsers hold a key of their own. The computers stay added.
		rows, err := tx.Query(q.ctx(), `UPDATE devices SET revoked_at=$2 WHERE viewer_user_id=$1 AND revoked_at IS NULL RETURNING id`, id, now)
		if err != nil {
			return err
		}
		if browsers, err = pgx.CollectRows(rows, pgx.RowTo[uuid.UUID]); err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `DELETE FROM device_tokens WHERE device_id = ANY($1)`, browsers); err != nil {
			return err
		}
		if err := s.revokeSessions(q.ctx(), tx, out, "user_changed", `s.user_id=$2`, id); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, auditEntry{Event: "owner.reset", Outcome: "success", ActorID: &id, ActorName: owner.Username,
			Metadata: map[string]string{"ip": q.ip}})
	})
	if err != nil {
		return err
	}
	for _, id := range browsers {
		s.hub.drop(id)
	}
	// Someone who tried too often before asking for the link can sign in now, also from here.
	keys := []string{key, "login-ip:" + q.ip, "login-id:" + owner.Username, "mfa:" + owner.ID.String(), "step-up:" + owner.ID.String()}
	if owner.Email != nil {
		keys = append(keys, "login-id:"+strings.ToLower(*owner.Email))
	}
	for _, k := range keys {
		s.limiter.reset(k)
	}
	return q.noContent()
}
