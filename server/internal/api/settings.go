package api

import (
	"context"
	"encoding/json"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
)

// Settings are behaviour and limits an owner or admin changes in the console. They are
// stored in the database and take effect at once, without a restart. The environment only
// gives the first values (REMVANTA_ORGANIZATION, REMVANTA_RELAY_HOST).

type securitySettings struct {
	SessionIdleMinutes  int `json:"session_idle_minutes"`
	SessionMaxDays      int `json:"session_max_days"`
	SignInAttempts      int `json:"sign_in_attempts"`
	SignInWindowMinutes int `json:"sign_in_window_minutes"`
	StepUpMinutes       int `json:"step_up_minutes"`
}

type relaySettings struct {
	Host string `json:"host"`
}

type retentionSettings struct {
	AuditDays   int `json:"audit_days"`   // 0 keeps the audit log for ever
	SessionDays int `json:"session_days"` // 0 keeps ended sessions for ever
}

type backupSettings struct {
	Automatic bool `json:"automatic"`
	Keep      int  `json:"keep"`
}

type devicesSettings struct {
	AllowRequests bool `json:"allow_requests"` // new computers may ask to be added
}

// settings is one consistent copy of every section. The server swaps the whole copy when a
// section changes, so a request never sees half of a change.
type settings struct {
	Organization string
	Security     securitySettings
	Relay        relaySettings
	Retention    retentionSettings
	Backup       backupSettings
	Devices      devicesSettings
	Email        emailSettings
	revisions    map[string]int
}

func (s *Server) defaultSettings() settings {
	return settings{
		Organization: s.cfg.Organization,
		Security:     securitySettings{SessionIdleMinutes: 720, SessionMaxDays: 30, SignInAttempts: 10, SignInWindowMinutes: 15, StepUpMinutes: 10},
		Relay:        relaySettings{Host: s.cfg.RelayHost},
		Retention:    retentionSettings{AuditDays: 365, SessionDays: 365},
		Backup:       backupSettings{Automatic: true, Keep: 7},
		Devices:      devicesSettings{AllowRequests: true},
		Email:        emailSettings{Port: 587, Security: "starttls"},
		revisions:    map[string]int{"general": 1, "security": 1, "relay": 1, "retention": 1, "backup": 1, "devices": 1, "email": 1},
	}
}

// set returns the settings in force now.
func (s *Server) set() *settings { return s.settings.Load() }

func (st *settings) sessionIdle() time.Duration {
	return time.Duration(st.Security.SessionIdleMinutes) * time.Minute
}
func (st *settings) sessionMax() time.Duration {
	return time.Duration(st.Security.SessionMaxDays) * 24 * time.Hour
}
func (st *settings) stepUp() time.Duration {
	return time.Duration(st.Security.StepUpMinutes) * time.Minute
}

// loadSettings reads every section. A section that was never saved has its default.
func (s *Server) loadSettings(ctx context.Context, q querier) error {
	st := s.defaultSettings()
	var general int
	if err := q.QueryRow(ctx, `SELECT name, settings_revision FROM tenants WHERE id=$1`, s.tenantID).Scan(&st.Organization, &general); err != nil {
		return err
	}
	st.revisions["general"] = general
	rows, err := q.Query(ctx, `SELECT section, value, revision FROM settings WHERE tenant_id=$1`, s.tenantID)
	if err != nil {
		return err
	}
	defer rows.Close()
	for rows.Next() {
		var section string
		var raw []byte
		var revision int
		if err := rows.Scan(&section, &raw, &revision); err != nil {
			return err
		}
		var target any
		switch section {
		case "security":
			target = &st.Security
		case "relay":
			target = &st.Relay
		case "retention":
			target = &st.Retention
		case "backup":
			target = &st.Backup
		case "devices":
			target = &st.Devices
		case "email":
			target = &st.Email
		default:
			continue
		}
		if err := json.Unmarshal(raw, target); err != nil {
			return err
		}
		st.revisions[section] = revision
	}
	if err := rows.Err(); err != nil {
		return err
	}
	s.settings.Store(&st)
	return nil
}

func (st *settings) section(name string) map[string]any {
	var value any
	switch name {
	case "general":
		value = map[string]any{"organization_name": st.Organization}
	case "security":
		value = st.Security
	case "relay":
		value = st.Relay
	case "retention":
		value = st.Retention
	case "backup":
		value = st.Backup
	case "devices":
		value = st.Devices
	case "email":
		value = shownEmail(st.Email)
	default:
		return nil
	}
	raw, _ := json.Marshal(value)
	out := map[string]any{}
	json.Unmarshal(raw, &out) //nolint:errcheck
	out["revision"] = st.revisions[name]
	return out
}

var settingsSections = []string{"general", "security", "relay", "retention", "backup", "devices", "email"}

func (s *Server) getSettings(q *request) error {
	st := s.set()
	out := map[string]any{}
	for _, name := range settingsSections {
		out[name] = st.section(name)
	}
	return q.json(http.StatusOK, out)
}

func between(fields map[string]string, name string, v, min, max int) {
	if v < min || v > max {
		fields[name] = "Must be between " + strconv.Itoa(min) + " and " + strconv.Itoa(max) + "."
	}
}

// zeroOrBetween is for "0 means never" values.
func zeroOrBetween(fields map[string]string, name string, v, min, max int) {
	if v != 0 && (v < min || v > max) {
		fields[name] = "Must be 0, or between " + strconv.Itoa(min) + " and " + strconv.Itoa(max) + "."
	}
}

// updateSettings replaces one section. The caller sends the revision it read in If-Match.
func (s *Server) updateSettings(q *request) error {
	name := q.r.PathValue("section")
	current := s.set()
	if current.section(name) == nil {
		return errNotFound
	}
	// Links for a new password and invitations of owners go through the mail server. Whoever chooses it could
	// read them and become an owner.
	if name == "email" && q.sess.User.Role != "owner" {
		return errForbidden
	}
	if err := q.requireRecent(); err != nil {
		return err
	}
	revision, err := strconv.Atoi(strings.Trim(q.r.Header.Get("If-Match"), `"`))
	if err != nil {
		return &apiError{Status: http.StatusPreconditionRequired, Code: "PRECONDITION_REQUIRED", Message: "Send the section's revision in If-Match."}
	}

	fields := map[string]string{}
	var value any
	organization := ""
	switch name {
	case "general":
		var body struct {
			OrganizationName string `json:"organization_name"`
		}
		if err := q.decode(&body); err != nil {
			return err
		}
		organization = strings.TrimSpace(body.OrganizationName)
		if organization == "" || len(organization) > 80 {
			fields["organization_name"] = "Use 1 to 80 characters."
		}
	case "security":
		var body securitySettings
		if err := q.decode(&body); err != nil {
			return err
		}
		between(fields, "session_idle_minutes", body.SessionIdleMinutes, 5, 1440)
		between(fields, "session_max_days", body.SessionMaxDays, 1, 90)
		between(fields, "sign_in_attempts", body.SignInAttempts, 3, 50)
		between(fields, "sign_in_window_minutes", body.SignInWindowMinutes, 1, 120)
		between(fields, "step_up_minutes", body.StepUpMinutes, 1, 60)
		value = body
	case "relay":
		var body relaySettings
		if err := q.decode(&body); err != nil {
			return err
		}
		body.Host = strings.TrimSpace(body.Host)
		if len(body.Host) > 253 || strings.ContainsAny(body.Host, " /:@?#") && !strings.Contains(body.Host, "::") {
			fields["host"] = "Use a host name or an address, without a port."
		}
		value = body
	case "retention":
		var body retentionSettings
		if err := q.decode(&body); err != nil {
			return err
		}
		zeroOrBetween(fields, "audit_days", body.AuditDays, 30, 3650)
		zeroOrBetween(fields, "session_days", body.SessionDays, 7, 3650)
		value = body
	case "backup":
		var body backupSettings
		if err := q.decode(&body); err != nil {
			return err
		}
		between(fields, "keep", body.Keep, 1, 60)
		value = body
	case "devices":
		var body devicesSettings
		if err := q.decode(&body); err != nil {
			return err
		}
		value = body
	case "email":
		var body emailInput
		if err := q.decode(&body); err != nil {
			return err
		}
		value = s.checkEmail(body, current.Email, fields)
	}
	if len(fields) > 0 {
		return errInvalid("Some values are not valid.", fields)
	}

	err = s.tx(q.ctx(), func(tx pgx.Tx) error {
		// One lock for all sections, so the copy in memory is rebuilt from a settled state.
		var general int
		if err := tx.QueryRow(q.ctx(), `SELECT settings_revision FROM tenants WHERE id=$1 FOR UPDATE`, s.tenantID).Scan(&general); err != nil {
			return err
		}
		have := general
		if name != "general" {
			have = 1
			if err := tx.QueryRow(q.ctx(), `SELECT revision FROM settings WHERE tenant_id=$1 AND section=$2`, s.tenantID, name).Scan(&have); err != nil && !isNoRows(err) {
				return err
			}
		}
		if have != revision {
			return &apiError{Status: http.StatusPreconditionFailed, Code: "REVISION_CONFLICT", Message: "Someone else changed these settings. Reload and try again."}
		}
		if name == "general" {
			if _, err := tx.Exec(q.ctx(), `UPDATE tenants SET name=$2, settings_revision=settings_revision+1 WHERE id=$1`, s.tenantID, organization); err != nil {
				return err
			}
		} else {
			raw, err := json.Marshal(value)
			if err != nil {
				return err
			}
			if _, err := tx.Exec(q.ctx(), `INSERT INTO settings (tenant_id, section, value, revision, updated_at) VALUES ($1,$2,$3,2,$4)
				ON CONFLICT (tenant_id, section) DO UPDATE SET value=$3, revision=settings.revision+1, updated_at=$4`, s.tenantID, name, raw, s.now()); err != nil {
				return err
			}
		}
		if err := s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "settings.updated", Metadata: map[string]string{"section": name}})); err != nil {
			return err
		}
		return s.loadSettings(q.ctx(), tx)
	})
	if err != nil {
		// The copy in memory may have been replaced by one read inside a transaction that
		// did not commit. Read it again from what is stored.
		s.loadSettings(context.WithoutCancel(q.ctx()), s.db) //nolint:errcheck
		return err
	}
	if name == "devices" && !s.set().Devices.AllowRequests {
		s.dropJoins()
	}
	out := s.set().section(name)
	q.w.Header().Set("ETag", strconv.Itoa(out["revision"].(int)))
	return q.json(http.StatusOK, out)
}

// ---------------------------------------------------------------- upkeep

// maintain deletes what the retention settings say is too old, and what has simply expired.
// It runs once an hour from Run.
func (s *Server) maintain(ctx context.Context) error {
	now, st := s.now(), s.set()
	counts := map[string]string{}
	err := s.tx(ctx, func(tx pgx.Tx) error {
		if st.Retention.AuditDays > 0 {
			tag, err := tx.Exec(ctx, `DELETE FROM audit_events WHERE tenant_id=$1 AND occurred_at < $2`, s.tenantID, now.AddDate(0, 0, -st.Retention.AuditDays))
			if err != nil {
				return err
			}
			if tag.RowsAffected() > 0 {
				counts["audit_events"] = strconv.FormatInt(tag.RowsAffected(), 10)
			}
		}
		if st.Retention.SessionDays > 0 {
			tag, err := tx.Exec(ctx, `DELETE FROM sessions WHERE tenant_id=$1 AND NOT active AND ended_at < $2`, s.tenantID, now.AddDate(0, 0, -st.Retention.SessionDays))
			if err != nil {
				return err
			}
			if tag.RowsAffected() > 0 {
				counts["sessions"] = strconv.FormatInt(tag.RowsAffected(), 10)
			}
		}
		day := now.Add(-24 * time.Hour)
		for _, sql := range []string{
			`DELETE FROM web_sessions WHERE expires_at < $1 OR idle_expires_at < $1 OR revoked_at < $1`,
			`DELETE FROM challenges WHERE expires_at < $1`,
			`DELETE FROM device_tokens WHERE expires_at < $1`,
			`DELETE FROM enrollment_tokens WHERE expires_at < $1 AND used_at IS NULL`,
			`DELETE FROM idempotency_keys WHERE created_at < $1`,
			`DELETE FROM webauthn_ceremonies WHERE expires_at < $1`,
			`DELETE FROM app_codes WHERE expires_at < $1`,
			`DELETE FROM owner_resets WHERE expires_at < $1`,
			`DELETE FROM password_resets WHERE expires_at < $1`,
			`DELETE FROM app_tokens WHERE family_expires_at < $1 OR refresh_expires_at < $1 OR revoked_at < $1`,
		} {
			if _, err := tx.Exec(ctx, sql, day); err != nil {
				return err
			}
		}
		if len(counts) == 0 {
			return nil
		}
		return s.audit(ctx, tx, auditEntry{Event: "retention.purged", Outcome: "success", ActorName: "server", Metadata: counts})
	})
	if err != nil {
		return err
	}
	return s.automaticBackup(ctx)
}
