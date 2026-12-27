package api

import (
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
	rows, err := s.db.Query(q.ctx(), `SELECT `+userColumns+` FROM users u WHERE u.tenant_id=$1 AND u.id > $2 ORDER BY u.id LIMIT $3`,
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
	emailed, problem := s.mailInvitation(q.ctx(), created, token, expires)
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
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	if body.Role != nil || body.Status != nil {
		if err := q.requireRecent(); err != nil {
			return err
		}
	}
	var updated user
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		current, err := scanUser(tx.QueryRow(q.ctx(), `SELECT `+userColumns+` FROM users u WHERE u.id=$1 AND u.tenant_id=$2 FOR UPDATE`, id, s.tenantID))
		if isNoRows(err) {
			return errNotFound
		} else if err != nil {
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
		// Only an owner may give, take away or disable the owner role.
		if (current.Role == "owner" || newRole == "owner") && q.sess.User.Role != "owner" && (newRole != current.Role || newStatus != current.Status) {
			return errForbidden
		}
		// There must always be one active owner left. Lock the owners so two requests
		// cannot each remove "the other one".
		if current.Role == "owner" && current.Status == "active" && (newRole != "owner" || newStatus != "active") {
			rows, err := tx.Query(q.ctx(), `SELECT id FROM users WHERE tenant_id=$1 AND role='owner' AND status='active' FOR UPDATE`, s.tenantID)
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
		}
		first, last := current.FirstName, current.LastName
		if body.FirstName != nil {
			first = *body.FirstName
		}
		if body.LastName != nil {
			last = *body.LastName
		}
		updated, err = scanUser(tx.QueryRow(q.ctx(), `UPDATE users AS u SET first_name=$2, last_name=$3, display_name=$4, role=$5, status=$6, updated_at=$7
			WHERE u.id=$1 RETURNING `+userColumns, id, first, last, fullName(first, last), newRole, newStatus, s.now()))
		if err != nil {
			return err
		}
		// A changed role or a disabled account ends that user's sessions at once.
		if newRole != current.Role || newStatus != current.Status {
			if _, err := tx.Exec(q.ctx(), `UPDATE web_sessions SET revoked_at=$2 WHERE user_id=$1 AND revoked_at IS NULL AND id<>$3`, id, s.now(), q.sess.ID); err != nil {
				return err
			}
			if err := s.revokeAppTokens(q.ctx(), tx, id); err != nil {
				return err
			}
			if err := s.revokeSessions(q.ctx(), tx, out, "user_changed", `s.user_id=$2`, id); err != nil {
				return err
			}
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "user.updated",
			Metadata: map[string]string{"user": updated.Username, "role": updated.Role, "status": updated.Status}}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, updated)
}
