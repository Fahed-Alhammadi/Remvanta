package api

import (
	"context"
	"net/http"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

var roles = map[string]bool{"owner": true, "admin": true, "technician": true, "viewer": true, "auditor": true}

func (s *Server) listUsers(q *request) error {
	after, limit, err := q.page()
	if err != nil {
		return err
	}
	rows, err := s.db.Query(q.ctx(), `SELECT `+userColumns+` FROM users u WHERE u.tenant_id=$1 AND u.deleted_at IS NULL AND u.id > $2 ORDER BY u.id LIMIT $3`,
		s.tenantID, after, limit+1)
	if err != nil {
		return err
	}
	defer rows.Close()
	items := []user{}
	for rows.Next() {
		u, err := scanUser(rows)
		if err != nil {
			return err
		}
		items = append(items, u)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return q.json(http.StatusOK, pageOf(items, limit, func(u user) uuid.UUID { return u.ID }))
}

// pageOf trims a list that was fetched with one extra row and adds the cursor for the next
// page when there is one.
func pageOf[T any](items []T, limit int, id func(T) uuid.UUID) map[string]any {
	out := map[string]any{}
	if len(items) > limit {
		items = items[:limit]
		out["next_cursor"] = id(items[limit-1]).String()
	}
	out["items"] = items
	return out
}

func (s *Server) inviteUser(q *request) error {
	var body struct {
		Username  string  `json:"username"`
		Email     *string `json:"email"`
		FirstName string  `json:"first_name"`
		LastName  string  `json:"last_name"`
		Role      string  `json:"role"`
		SendEmail *bool   `json:"send_email"` // left out: yes
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	fields := map[string]string{}
	if !usernamePattern.MatchString(body.Username) {
		fields["username"] = "Use 2 to 63 lowercase letters, digits, dots, dashes or underscores."
	}
	if !roles[body.Role] {
		fields["role"] = "Not a role."
	}
	if body.Email != nil {
		clean, ok := cleanEmail(*body.Email)
		if !ok || clean == nil {
			fields["email"] = "Not a valid email address."
		}
		body.Email = clean
	}
	namesInto(fields, &body.FirstName, &body.LastName)
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	// Only an owner can create another owner.
	if body.Role == "owner" && q.sess.User.Role != "owner" {
		return errForbidden
	}
	// The answer holds the invitation. Without a fresh proof a stolen browser session could
	// become a new owner, who then gives every proof with a second step of their own.
	if err := q.requireRecent(); err != nil {
		return err
	}
	token, expires := secure.NewToken(), s.now().Add(invitationTTL)
	var created user
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		var err error
		created, err = scanUser(tx.QueryRow(q.ctx(), `INSERT INTO users AS u (id, tenant_id, username, email, display_name, role, status, invite_token_hash, invite_expires_at, first_name, last_name)
			VALUES ($1,$2,$3,$4,$5,$6,'invited',$7,$8,$9,$10) RETURNING `+userColumns,
			uuid.Must(uuid.NewV7()), s.tenantID, body.Username, body.Email, fullName(body.FirstName, body.LastName), body.Role, secure.HashToken(token), expires, body.FirstName, body.LastName))
		if isUnique(err) {
			return errConflict("ALREADY_EXISTS", "A user with that username or email already exists.")
		} else if err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "user.invited", Metadata: map[string]string{"user": created.Username, "role": created.Role}}))
	})
	if err != nil {
		return err
	}
	emailed, problem := false, ""
	if body.SendEmail == nil || *body.SendEmail {
		emailed, problem = s.mailInvitation(q.ctx(), created, token, expires)
	}
	out := map[string]any{"user": created, "invitation_token": token, "expires_at": expires, "emailed": emailed}
	if problem != "" {
		out["email_problem"] = problem
	}
	return q.json(http.StatusCreated, out)
}

// acceptInvitation is public: the token is the proof. Every failure gives the same answer.
func (s *Server) acceptInvitation(q *request) error {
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
	key := "invite-ip:" + q.ip
	if wait, blocked := s.limiter.blocked(key, s.now()); blocked {
		return errRateLimited(wait)
	}
	hash := secure.HashPassword(body.Password, s.cfg.PasswordParams)
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		var id uuid.UUID
		var name string
		err := tx.QueryRow(q.ctx(), `UPDATE users SET status='active', password_hash=$3, invite_token_hash=NULL, invite_expires_at=NULL, updated_at=$2
			WHERE tenant_id=$4 AND invite_token_hash=$1 AND invite_expires_at > $2 AND status='invited' RETURNING id, username`,
			secure.HashToken(body.Token), s.now(), hash, s.tenantID).Scan(&id, &name)
		if isNoRows(err) {
			s.limiter.fail(key, s.now())
			return &apiError{Status: http.StatusBadRequest, Code: "INVITATION_INVALID", Message: "This invitation is not valid or has expired."}
		} else if err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, auditEntry{Event: "user.invitation_accepted", Outcome: "success", ActorID: &id, ActorName: name,
			Metadata: map[string]string{"ip": q.ip}})
	}); err != nil {
		return err
	}
	return q.noContent()
}

func (s *Server) updateUser(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var body struct {
		FirstName *string `json:"first_name"`
		LastName  *string `json:"last_name"`
		Role      *string `json:"role"`
		Status    *string `json:"status"`
		Email     *string `json:"email"` // empty takes it away
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if body.Role != nil && !roles[*body.Role] {
		return errField("role", "Not a role.")
	}
	if body.Status != nil && *body.Status != "active" && *body.Status != "disabled" {
		return errField("status", "Must be active or disabled.")
	}
	fields := map[string]string{}
	namesInto(fields, body.FirstName, body.LastName)
	var email *string
	if body.Email != nil {
		var ok bool
		if email, ok = cleanEmail(*body.Email); !ok {
			fields["email"] = "Not a valid email address."
		} else if id == q.sess.User.ID {
			fields["email"] = "Change your own address on your Account page."
		}
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	// Links go to the address, so it counts as much as a role.
	if body.Role != nil || body.Status != nil || body.Email != nil {
		if err := q.requireRecent(); err != nil {
			return err
		}
	}
	var updated user
	var browsers []uuid.UUID
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		current, err := q.lockUser(tx, id)
		if err != nil {
			return err
		}
		newRole, newStatus := current.Role, current.Status
		if body.Role != nil {
			newRole = *body.Role
		}
		if body.Status != nil {
			if current.Status == "invited" && *body.Status == "active" {
				return errConflict("NOT_ACCEPTED", "This user has not accepted the invitation yet.")
			}
			newStatus = *body.Status
		}
		// Only an owner may give the owner role. lockUser keeps everybody else away from owners.
		if newRole == "owner" && q.sess.User.Role != "owner" {
			return errForbidden
		}
		// Somebody becomes an owner with nothing but the name: an admin may have set the password or the address, or
		// signed in as them and added a passkey. The owner gives them a new invitation.
		promoted := newRole == "owner" && current.Role != "owner"
		var password bool
		if err := tx.QueryRow(q.ctx(), `SELECT password_hash IS NOT NULL FROM users WHERE id=$1`, id).Scan(&password); err != nil {
			return err
		}
		// An account without a password waits for its invitation, also one that was disabled before that.
		if newStatus == "active" && (promoted || !password) {
			newStatus = "invited"
		}
		// There must always be one active owner left. Lock the owners so two requests
		// cannot each remove "the other one".
		if current.Role == "owner" && current.Status == "active" && (newRole != "owner" || newStatus != "active") {
			if err := s.anotherOwner(q, tx); err != nil {
				return err
			}
		}
		first, last := current.FirstName, current.LastName
		if body.FirstName != nil {
			first = *body.FirstName
		}
		if body.LastName != nil {
			last = *body.LastName
		}
		newEmail := current.Email
		if body.Email != nil {
			newEmail = email
		} else if promoted {
			newEmail = nil
		}
		moved := !sameText(current.Email, newEmail)
		// The open links end with every such change: one that went to the old address, one that somebody kept from
		// before the account was disabled, and above all one an admin made before this person became an owner.
		ends := moved || newRole != current.Role || newStatus != current.Status
		updated, err = scanUser(tx.QueryRow(q.ctx(), `UPDATE users AS u SET first_name=$2, last_name=$3, display_name=$4, role=$5, status=$6, updated_at=$7, email=$8,
			invite_token_hash=CASE WHEN $9 THEN NULL ELSE invite_token_hash END, invite_expires_at=CASE WHEN $9 THEN NULL ELSE invite_expires_at END
			WHERE u.id=$1 RETURNING `+userColumns, id, first, last, fullName(first, last), newRole, newStatus, s.now(), newEmail, ends))
		if isUnique(err) {
			return errField("email", "Another user has this address.")
		} else if err != nil {
			return err
		}
		if ends {
			if _, err := tx.Exec(q.ctx(), `DELETE FROM password_resets WHERE user_id=$1`, id); err != nil {
				return err
			}
		}
		if promoted {
			for _, sql := range []string{
				`UPDATE users SET password_hash=NULL, totp_secret=NULL, totp_pending_secret=NULL, totp_last_step=0 WHERE id=$1`,
				`DELETE FROM passkeys WHERE user_id=$1`,
				`DELETE FROM recovery_codes WHERE user_id=$1`,
				`DELETE FROM webauthn_ceremonies WHERE user_id=$1`,
			} {
				if _, err := tx.Exec(q.ctx(), sql, id); err != nil {
					return err
				}
			}
			updated.MFAEnabled = false
			if browsers, err = s.revokeBrowsers(q.ctx(), tx, id); err != nil {
				return err
			}
		}
		// A changed role or a disabled account ends that user's sessions at once.
		if newRole != current.Role || newStatus != current.Status {
			if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET revoked_at=$2 WHERE user_id=$1 AND revoked_at IS NULL AND id<>$3`, id, s.now(), q.sess.ID); err != nil {
				return err
			}
			if err := s.revokeAppTokens(q.ctx(), tx, id); err != nil {
				return err
			}
			if _, err := tx.Exec(q.ctx(), `DELETE FROM enrollment_tokens WHERE issued_by=$1 AND used_at IS NULL`, id); err != nil {
				return err
			}
			if err := s.revokeSessions(q.ctx(), tx, out, "user_changed", `s.user_id=$2`, id); err != nil {
				return err
			}
		}
		meta := map[string]string{"user": updated.Username, "role": updated.Role, "status": updated.Status}
		if moved {
			meta["email"] = "changed"
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "user.updated", Metadata: meta}))
	})
	if err != nil {
		return err
	}
	for _, browser := range browsers {
		s.hub.drop(browser)
	}
	return q.json(http.StatusOK, updated)
}

func sameText(a, b *string) bool { return a == b || a != nil && b != nil && *a == *b }

// lockUser locks somebody a person manages, and gives them as they are now. Only an owner reaches an owner.
// The rows are locked in one order, and the owners with them for anotherOwner, so that people who change each other
// do not wait for each other for ever.
func (q *request) lockUser(tx pgx.Tx, id uuid.UUID) (user, error) {
	if _, err := tx.Exec(q.ctx(), `SELECT 1 FROM users WHERE id = ANY($1) OR (tenant_id=$2 AND role='owner' AND status='active') ORDER BY id FOR UPDATE`,
		[]uuid.UUID{id, q.sess.User.ID}, q.s.tenantID); err != nil {
		return user{}, err
	}
	if err := q.stillSignedIn(tx); err != nil {
		return user{}, err
	}
	found, err := scanUser(tx.QueryRow(q.ctx(), `SELECT `+userColumns+` FROM users u WHERE u.id=$1 AND u.tenant_id=$2 AND u.deleted_at IS NULL`, id, q.s.tenantID))
	if isNoRows(err) {
		return user{}, errNotFound
	} else if err != nil {
		return user{}, err
	}
	if found.Role == "owner" && q.sess.User.Role != "owner" {
		return user{}, errForbidden
	}
	return found, nil
}

// anotherOwner refuses when there is only one active owner. The owners are locked (lockUser), so two requests cannot
// each remove "the other one".
func (s *Server) anotherOwner(q *request, tx pgx.Tx) error {
	rows, err := tx.Query(q.ctx(), `SELECT id FROM users WHERE tenant_id=$1 AND role='owner' AND status='active'`, s.tenantID)
	if err != nil {
		return err
	}
	owners, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
	if err != nil {
		return err
	}
	if len(owners) <= 1 {
		return errConflict("LAST_OWNER", "The last owner cannot be removed or disabled.")
	}
	return nil
}

// linkForUser makes a new link for somebody: an invitation for a person who has not accepted theirs, else one for a
// new password. The links before it stop working. It is on the page once, and goes out by email when asked.
func (s *Server) linkForUser(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var body struct {
		SendEmail bool `json:"send_email"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if id == q.sess.User.ID {
		return errConflict("OWN_ACCOUNT", "Change your own password on your Account page.")
	}
	// Whoever holds the link can sign in as that person when they have no second step.
	if err := q.requireRecent(); err != nil {
		return err
	}
	now := s.now()
	token, expires, kind := secure.NewToken(), now.Add(invitationTTL), "password"
	var u user
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		var err error
		if u, err = q.lockUser(tx, id); err != nil {
			return err
		}
		event := "user.password_link"
		switch u.Status {
		case "invited":
			kind, event = "invitation", "user.invitation_link"
			if _, err := tx.Exec(q.ctx(), `UPDATE users SET invite_token_hash=$2, invite_expires_at=$3, updated_at=$4 WHERE id=$1`, id, secure.HashToken(token), expires, now); err != nil {
				return err
			}
			u.InvitedUntil = &expires
		case "active":
			if _, err := tx.Exec(q.ctx(), `DELETE FROM password_resets WHERE user_id=$1`, id); err != nil {
				return err
			}
			if _, err := tx.Exec(q.ctx(), `INSERT INTO password_resets (user_id, token_hash, created_at, expires_at) VALUES ($1,$2,$3,$4)`, id, secure.HashToken(token), now, expires); err != nil {
				return err
			}
		default:
			return errConflict("USER_DISABLED", "This account is disabled. Enable it first.")
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: event, Metadata: map[string]string{"user": u.Username}}))
	}); err != nil {
		return err
	}
	emailed, problem := false, ""
	if body.SendEmail && kind == "invitation" {
		emailed, problem = s.mailInvitation(q.ctx(), u, token, expires)
	} else if body.SendEmail {
		emailed, problem = s.mailPasswordLink(q.ctx(), u, token, expires)
	}
	out := map[string]any{"user": u, "kind": kind, "token": token, "expires_at": expires, "emailed": emailed}
	if problem != "" {
		out["email_problem"] = problem
	}
	return q.json(http.StatusCreated, out)
}

// deleteUser takes a person off this server for good. The row stays, without what is personal and what signs in,
// because past sessions name it. The username is free again.
func (s *Server) deleteUser(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	if id == q.sess.User.ID {
		return errConflict("OWN_ACCOUNT", "You cannot delete your own account.")
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	var browsers []uuid.UUID
	if err := s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		u, err := q.lockUser(tx, id)
		if err != nil {
			return err
		}
		if u.Role == "owner" && u.Status == "active" {
			if err := s.anotherOwner(q, tx); err != nil {
				return err
			}
		}
		if err := s.revokeAppTokens(q.ctx(), tx, id); err != nil {
			return err
		}
		// Before the sessions, as when the members of a group are changed.
		if _, err := tx.Exec(q.ctx(), `DELETE FROM group_members WHERE user_id=$1`, id); err != nil {
			return err
		}
		if browsers, err = s.revokeBrowsers(q.ctx(), tx, id); err != nil {
			return err
		}
		if err := s.revokeSessions(q.ctx(), tx, out, "user_changed", `s.user_id=$2`, id); err != nil {
			return err
		}
		for _, sql := range []string{
			`DELETE FROM web_sessions WHERE user_id=$1`,
			`DELETE FROM app_tokens WHERE user_id=$1`,
			`DELETE FROM recovery_codes WHERE user_id=$1`,
			`DELETE FROM passkeys WHERE user_id=$1`,
			`DELETE FROM webauthn_ceremonies WHERE user_id=$1`,
			`DELETE FROM password_resets WHERE user_id=$1`,
			`DELETE FROM owner_resets WHERE user_id=$1`,
			`DELETE FROM idempotency_keys WHERE user_id=$1`,
			`DELETE FROM user_pictures WHERE user_id=$1`,
			`DELETE FROM enrollment_tokens WHERE issued_by=$1 AND used_at IS NULL`,
		} {
			if _, err := tx.Exec(q.ctx(), sql, id); err != nil {
				return err
			}
		}
		if _, err := tx.Exec(q.ctx(), `UPDATE users SET status='disabled', deleted_at=$2, updated_at=$2, email=NULL, first_name='', last_name='', display_name='',
			password_hash=NULL, totp_secret=NULL, totp_pending_secret=NULL, totp_last_step=0, invite_token_hash=NULL, invite_expires_at=NULL WHERE id=$1`, id, s.now()); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "user.deleted", Metadata: map[string]string{"user": u.Username, "role": u.Role}}))
	}); err != nil {
		return err
	}
	for _, browser := range browsers {
		s.hub.drop(browser)
	}
	return q.noContent()
}

// revokeBrowsers takes the keys of a person's browsers away. The caller drops them from the hub after the commit.
func (s *Server) revokeBrowsers(ctx context.Context, tx pgx.Tx, userID uuid.UUID) ([]uuid.UUID, error) {
	rows, err := tx.Query(ctx, `UPDATE devices SET revoked_at=$2 WHERE viewer_user_id=$1 AND revoked_at IS NULL RETURNING id`, userID, s.now())
	if err != nil {
		return nil, err
	}
	browsers, err := pgx.CollectRows(rows, pgx.RowTo[uuid.UUID])
	if err != nil {
		return nil, err
	}
	_, err = tx.Exec(ctx, `DELETE FROM device_tokens WHERE device_id = ANY($1)`, browsers)
	return browsers, err
}
