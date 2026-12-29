package api

import (
	"net/http"
	"slices"
	"strconv"
	"strings"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
)

var capabilityOrder = []string{"view", "control", "clipboard", "files", "browse", "audio", "restart"}

// cleanCapabilities checks a list against the known names and returns it in a fixed order.
// Unknown names and repeats are refused, as the contract says.
func cleanCapabilities(in []string) ([]string, bool) {
	out := []string{}
	for _, name := range capabilityOrder {
		if slices.Contains(in, name) {
			out = append(out, name)
		}
	}
	return out, len(out) == len(in)
}

// ---------------------------------------------------------------- policies

// Policies, groups and their members decide who reaches which computer, and how. Every change
// of them needs a fresh proof of who is asking (requireRecent).

type policy struct {
	ID                       uuid.UUID `json:"id"`
	Name                     string    `json:"name"`
	Revision                 int       `json:"revision"`
	AllowedCapabilities      []string  `json:"allowed_capabilities"`
	UnattendedAllowed        bool      `json:"unattended_allowed"`
	BrowserUnattendedAllowed bool      `json:"browser_unattended_allowed"`
	// False keeps the clipboard out of sessions that nobody at the host answered.
	UnattendedClipboardAllowed bool `json:"unattended_clipboard_allowed"`
	MaxSessionSeconds          int  `json:"max_session_seconds"`
	ApprovalTimeoutSeconds     int  `json:"approval_timeout_seconds"`
	GroupCount                 int  `json:"group_count"`
}

const policyColumns = `p.id, p.name, p.revision, p.allowed_capabilities, p.unattended_allowed, p.browser_unattended_allowed, p.unattended_clipboard_allowed,
	p.max_session_seconds, p.approval_timeout_seconds, (SELECT count(*) FROM groups g WHERE g.policy_id = p.id)`

func scanPolicy(row pgx.Row) (policy, error) {
	var p policy
	return p, row.Scan(&p.ID, &p.Name, &p.Revision, &p.AllowedCapabilities, &p.UnattendedAllowed, &p.BrowserUnattendedAllowed, &p.UnattendedClipboardAllowed,
		&p.MaxSessionSeconds, &p.ApprovalTimeoutSeconds, &p.GroupCount)
}

// auditFacts is what the log says about a policy that was made or changed: what it allows now.
func (p policy) auditFacts() map[string]string {
	return map[string]string{"policy": p.Name, "revision": strconv.Itoa(p.Revision), "allowed": strings.Join(p.AllowedCapabilities, " "),
		"unattended": strconv.FormatBool(p.UnattendedAllowed), "unattended_clipboard": strconv.FormatBool(p.UnattendedClipboardAllowed)}
}

type policyInput struct {
	Name                     string   `json:"name"`
	AllowedCapabilities      []string `json:"allowed_capabilities"`
	UnattendedAllowed        *bool    `json:"unattended_allowed"`
	BrowserUnattendedAllowed *bool    `json:"browser_unattended_allowed"`
	// Optional, so older clients keep working: left out, a new policy allows it and an
	// existing one keeps what it has.
	UnattendedClipboardAllowed *bool `json:"unattended_clipboard_allowed"`
	MaxSessionSeconds          int   `json:"max_session_seconds"`
	ApprovalTimeoutSeconds     int   `json:"approval_timeout_seconds"`
}

func (in *policyInput) validate() error {
	fields := map[string]string{}
	in.Name = strings.TrimSpace(in.Name)
	if in.Name == "" || len(in.Name) > 64 {
		fields["name"] = "Use 1 to 64 characters."
	}
	caps, ok := cleanCapabilities(in.AllowedCapabilities)
	if !ok || in.AllowedCapabilities == nil {
		fields["allowed_capabilities"] = "Contains an unknown capability."
	}
	in.AllowedCapabilities = caps
	if in.UnattendedAllowed == nil || in.BrowserUnattendedAllowed == nil {
		fields["unattended_allowed"] = "Required."
	} else if *in.BrowserUnattendedAllowed && !*in.UnattendedAllowed {
		fields["browser_unattended_allowed"] = "Needs unattended access to be allowed."
	}
	if in.MaxSessionSeconds < 60 || in.MaxSessionSeconds > 28800 {
		fields["max_session_seconds"] = "Must be between 60 and 28800."
	}
	if in.ApprovalTimeoutSeconds < 15 || in.ApprovalTimeoutSeconds > 60 {
		fields["approval_timeout_seconds"] = "Must be between 15 and 60."
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	return nil
}

func (s *Server) listPolicies(q *request) error {
	after, limit, err := q.page()
	if err != nil {
		return err
	}
	rows, err := s.db.Query(q.ctx(), `SELECT `+policyColumns+` FROM policies p WHERE p.tenant_id=$1 AND p.id > $2 ORDER BY p.id LIMIT $3`, s.tenantID, after, limit+1)
	if err != nil {
		return err
	}
	defer rows.Close()
	items := []policy{}
	for rows.Next() {
		p, err := scanPolicy(rows)
		if err != nil {
			return err
		}
		items = append(items, p)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return q.json(http.StatusOK, pageOf(items, limit, func(p policy) uuid.UUID { return p.ID }))
}

func (s *Server) createPolicy(q *request) error {
	var in policyInput
	if err := q.decode(&in); err != nil {
		return err
	}
	if err := in.validate(); err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	var created policy
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		var err error
		created, err = scanPolicy(tx.QueryRow(q.ctx(), `INSERT INTO policies AS p (id, tenant_id, name, allowed_capabilities, unattended_allowed, browser_unattended_allowed, max_session_seconds, approval_timeout_seconds, unattended_clipboard_allowed)
			VALUES ($1,$2,$3,$4,$5,$6,$7,$8,COALESCE($9, true)) RETURNING `+policyColumns, uuid.Must(uuid.NewV7()), s.tenantID, in.Name, in.AllowedCapabilities,
			*in.UnattendedAllowed, *in.BrowserUnattendedAllowed, in.MaxSessionSeconds, in.ApprovalTimeoutSeconds, in.UnattendedClipboardAllowed))
		if isUnique(err) {
			return errConflict("ALREADY_EXISTS", "A policy with that name already exists.")
		} else if err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "policy.created", Metadata: created.auditFacts()}))
	})
	if err != nil {
		return err
	}
	q.w.Header().Set("ETag", strconv.Itoa(created.Revision))
	return q.json(http.StatusCreated, created)
}

// updatePolicy replaces a policy's settings. The caller must send the revision it read in
// If-Match, so two administrators cannot silently overwrite each other.
func (s *Server) updatePolicy(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	revision, err := strconv.Atoi(strings.Trim(q.r.Header.Get("If-Match"), `"`))
	if err != nil {
		return &apiError{Status: http.StatusPreconditionRequired, Code: "PRECONDITION_REQUIRED", Message: "Send the policy's revision in If-Match."}
	}
	var in policyInput
	if err := q.decode(&in); err != nil {
		return err
	}
	if err := in.validate(); err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	var updated policy
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		var current int
		if err := tx.QueryRow(q.ctx(), `SELECT revision FROM policies WHERE id=$1 AND tenant_id=$2 FOR UPDATE`, id, s.tenantID).Scan(&current); isNoRows(err) {
			return errNotFound
		} else if err != nil {
			return err
		}
		if current != revision {
			return &apiError{Status: http.StatusPreconditionFailed, Code: "CHANGED", Message: "This policy changed. Reload before saving."}
		}
		updated, err = scanPolicy(tx.QueryRow(q.ctx(), `UPDATE policies AS p SET name=$2, allowed_capabilities=$3, unattended_allowed=$4, browser_unattended_allowed=$5,
			max_session_seconds=$6, approval_timeout_seconds=$7, revision=revision+1, updated_at=$8,
			unattended_clipboard_allowed=COALESCE($9, p.unattended_clipboard_allowed) WHERE p.id=$1 RETURNING `+policyColumns,
			id, in.Name, in.AllowedCapabilities, *in.UnattendedAllowed, *in.BrowserUnattendedAllowed, in.MaxSessionSeconds, in.ApprovalTimeoutSeconds, s.now(), in.UnattendedClipboardAllowed))
		if isUnique(err) {
			return errConflict("ALREADY_EXISTS", "A policy with that name already exists.")
		} else if err != nil {
			return err
		}
		// A grant names the revision it was given under. That revision is gone.
		if err := s.revokeSessions(q.ctx(), tx, out, "policy_changed", `s.policy_id=$2`, id); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "policy.updated", Metadata: updated.auditFacts()}))
	})
	if err != nil {
		return err
	}
	q.w.Header().Set("ETag", strconv.Itoa(updated.Revision))
	return q.json(http.StatusOK, updated)
}

// ---------------------------------------------------------------- groups

type group struct {
	ID          uuid.UUID `json:"id"`
	Name        string    `json:"name"`
	Description string    `json:"description,omitempty"`
	PolicyID    uuid.UUID `json:"policy_id"`
	DeviceCount int       `json:"device_count"`
	MemberCount int       `json:"member_count"`
}

const groupColumns = `g.id, g.name, g.description, g.policy_id,
	(SELECT count(*) FROM devices d WHERE d.group_id = g.id AND d.revoked_at IS NULL AND NOT d.app_only),
	(SELECT count(*) FROM group_members m WHERE m.group_id = g.id)`

func scanGroup(row pgx.Row) (group, error) {
	var g group
	return g, row.Scan(&g.ID, &g.Name, &g.Description, &g.PolicyID, &g.DeviceCount, &g.MemberCount)
}

type groupInput struct {
	Name        string    `json:"name"`
	Description string    `json:"description"`
	PolicyID    uuid.UUID `json:"policy_id"`
}

func (in *groupInput) validate() error {
	in.Name = strings.TrimSpace(in.Name)
	fields := map[string]string{}
	if in.Name == "" || len(in.Name) > 64 {
		fields["name"] = "Use 1 to 64 characters."
	}
	if len(in.Description) > 256 {
		fields["description"] = "At most 256 characters."
	}
	if in.PolicyID == uuid.Nil {
		fields["policy_id"] = "Required."
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}
	return nil
}

func (s *Server) listGroups(q *request) error {
	after, limit, err := q.page()
	if err != nil {
		return err
	}
	rows, err := s.db.Query(q.ctx(), `SELECT `+groupColumns+` FROM groups g WHERE g.tenant_id=$1 AND g.id > $2 ORDER BY g.id LIMIT $3`, s.tenantID, after, limit+1)
	if err != nil {
		return err
	}
	defer rows.Close()
	items := []group{}
	for rows.Next() {
		g, err := scanGroup(rows)
		if err != nil {
			return err
		}
		items = append(items, g)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return q.json(http.StatusOK, pageOf(items, limit, func(g group) uuid.UUID { return g.ID }))
}

func (s *Server) policyExists(q *request, tx pgx.Tx, id uuid.UUID) error {
	var ok bool
	if err := tx.QueryRow(q.ctx(), `SELECT EXISTS (SELECT 1 FROM policies WHERE id=$1 AND tenant_id=$2)`, id, s.tenantID).Scan(&ok); err != nil {
		return err
	}
	if !ok {
		return errField("policy_id", "No such policy.")
	}
	return nil
}

func (s *Server) createGroup(q *request) error {
	var in groupInput
	if err := q.decode(&in); err != nil {
		return err
	}
	if err := in.validate(); err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	var created group
	err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := s.policyExists(q, tx, in.PolicyID); err != nil {
			return err
		}
		var err error
		created, err = scanGroup(tx.QueryRow(q.ctx(), `INSERT INTO groups AS g (id, tenant_id, name, description, policy_id) VALUES ($1,$2,$3,$4,$5) RETURNING `+groupColumns,
			uuid.Must(uuid.NewV7()), s.tenantID, in.Name, in.Description, in.PolicyID))
		if isUnique(err) {
			return errConflict("ALREADY_EXISTS", "A group with that name already exists.")
		} else if err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "group.created", Metadata: map[string]string{"group": created.Name}}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusCreated, created)
}

func (s *Server) updateGroup(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var in groupInput
	if err := q.decode(&in); err != nil {
		return err
	}
	if err := in.validate(); err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	var updated group
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		if err := s.policyExists(q, tx, in.PolicyID); err != nil {
			return err
		}
		// Another policy for the group changes the rules of what runs now, so that ends.
		var before uuid.UUID
		if err := tx.QueryRow(q.ctx(), `SELECT policy_id FROM groups WHERE id=$1 AND tenant_id=$2 FOR UPDATE`, id, s.tenantID).Scan(&before); isNoRows(err) {
			return errNotFound
		} else if err != nil {
			return err
		}
		if before != in.PolicyID {
			if err := s.revokeSessions(q.ctx(), tx, out, "policy_changed", `s.host_device_id IN (SELECT d.id FROM devices d WHERE d.group_id=$2)`, id); err != nil {
				return err
			}
		}
		var err error
		updated, err = scanGroup(tx.QueryRow(q.ctx(), `UPDATE groups AS g SET name=$3, description=$4, policy_id=$5 WHERE g.id=$1 AND g.tenant_id=$2 RETURNING `+groupColumns,
			id, s.tenantID, in.Name, in.Description, in.PolicyID))
		if isNoRows(err) {
			return errNotFound
		} else if isUnique(err) {
			return errConflict("ALREADY_EXISTS", "A group with that name already exists.")
		} else if err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "group.updated", Metadata: map[string]string{"group": updated.Name}}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, updated)
}

func (s *Server) deleteGroup(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		var name string
		var devices int
		err := tx.QueryRow(q.ctx(), `SELECT name, (SELECT count(*) FROM devices d WHERE d.group_id=g.id) FROM groups g WHERE g.id=$1 AND g.tenant_id=$2 FOR UPDATE`,
			id, s.tenantID).Scan(&name, &devices)
		if isNoRows(err) {
			return errNotFound
		} else if err != nil {
			return err
		}
		// Revoked devices count too: their history still points at the group.
		if devices > 0 {
			return errConflict("GROUP_NOT_EMPTY", "Move or remove this group's devices first.")
		}
		if _, err := tx.Exec(q.ctx(), `DELETE FROM groups WHERE id=$1`, id); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "group.deleted", Metadata: map[string]string{"group": name}}))
	}); err != nil {
		return err
	}
	return q.noContent()
}

type groupMember struct {
	UserID       uuid.UUID `json:"user_id"`
	Capabilities []string  `json:"capabilities"`
}

func (s *Server) groupMembers(q *request, db querier, id uuid.UUID) ([]groupMember, error) {
	rows, err := db.Query(q.ctx(), `SELECT user_id, capabilities FROM group_members WHERE group_id=$1 ORDER BY user_id`, id)
	if err != nil {
		return nil, err
	}
	members, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (groupMember, error) {
		var m groupMember
		return m, row.Scan(&m.UserID, &m.Capabilities)
	})
	if members == nil {
		members = []groupMember{}
	}
	return members, err
}

func (s *Server) groupExists(q *request, db querier, id uuid.UUID) (string, error) {
	var name string
	err := db.QueryRow(q.ctx(), `SELECT name FROM groups WHERE id=$1 AND tenant_id=$2`, id, s.tenantID).Scan(&name)
	if isNoRows(err) {
		return "", errNotFound
	}
	return name, err
}

func (s *Server) listGroupMembers(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	if _, err := s.groupExists(q, s.db, id); err != nil {
		return err
	}
	members, err := s.groupMembers(q, s.db, id)
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"items": members})
}

// replaceGroupMembers sets who belongs to a group and what each may ask for there. A
// member's capabilities are a ceiling: the group's policy and the host still decide.
func (s *Server) replaceGroupMembers(q *request) error {
	id, err := q.pathID()
	if err != nil {
		return err
	}
	var body struct {
		Items []groupMember `json:"items"`
	}
	if err := q.decode(&body); err != nil {
		return err
	}
	if body.Items == nil || len(body.Items) > 1000 {
		return errField("items", "Send a list of at most 1000 members.")
	}
	seen := map[uuid.UUID]bool{}
	for i := range body.Items {
		caps, ok := cleanCapabilities(body.Items[i].Capabilities)
		if !ok || seen[body.Items[i].UserID] {
			return errField("items", "Contains an unknown capability or the same user twice.")
		}
		seen[body.Items[i].UserID] = true
		body.Items[i].Capabilities = caps
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	var members []groupMember
	err = s.inTx(q.ctx(), func(tx pgx.Tx, out *outbox) error {
		name, err := s.groupExists(q, tx, id)
		if err != nil {
			return err
		}
		// First the people, as in deleteUser. Somebody who is just being deleted is gone when this lock is there.
		people := []uuid.UUID{q.sess.User.ID}
		for _, m := range body.Items {
			people = append(people, m.UserID)
		}
		if _, err := tx.Exec(q.ctx(), `SELECT 1 FROM users WHERE id = ANY($1) ORDER BY id FOR UPDATE`, people); err != nil {
			return err
		}
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		if _, err := tx.Exec(q.ctx(), `DELETE FROM group_members WHERE group_id=$1`, id); err != nil {
			return err
		}
		for _, m := range body.Items {
			tag, err := tx.Exec(q.ctx(), `INSERT INTO group_members (group_id, user_id, capabilities)
				SELECT $1, u.id, $3 FROM users u WHERE u.id=$2 AND u.tenant_id=$4 AND u.deleted_at IS NULL`, id, m.UserID, m.Capabilities, s.tenantID)
			if err != nil {
				return err
			}
			if tag.RowsAffected() != 1 {
				return errField("items", "Contains a user that does not exist.")
			}
		}
		// Sessions of people who are no longer members, or whose capabilities here were
		// narrowed below what they were offered, end now. Owners and admins do not depend
		// on membership.
		if err := s.revokeSessions(q.ctx(), tx, out, "membership_changed", `s.host_device_id IN (SELECT d.id FROM devices d WHERE d.group_id=$2)
			AND s.user_id IN (SELECT u.id FROM users u WHERE u.role NOT IN ('owner','admin'))
			AND NOT EXISTS (SELECT 1 FROM group_members m WHERE m.group_id=$2 AND m.user_id=s.user_id AND m.capabilities @> s.offered_capabilities)`, id); err != nil {
			return err
		}
		if members, err = s.groupMembers(q, tx, id); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "group.members_changed",
			Metadata: map[string]string{"group": name, "members": strconv.Itoa(len(members))}}))
	})
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, map[string]any{"items": members})
}
