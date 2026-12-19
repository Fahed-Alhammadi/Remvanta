package api

import (
	"encoding/csv"
	"encoding/json"
	"fmt"
	"net/http"
	"sort"
	"strings"
	"time"

	"github.com/google/uuid"
)

type auditEvent struct {
	ID         uuid.UUID         `json:"id"`
	Event      string            `json:"event"`
	Outcome    string            `json:"outcome"`
	OccurredAt time.Time         `json:"occurred_at"`
	ActorID    *uuid.UUID        `json:"actor_id,omitempty"`
	ActorName  string            `json:"actor_name,omitempty"`
	DeviceID   *uuid.UUID        `json:"device_id,omitempty"`
	DeviceName string            `json:"device_name,omitempty"`
	SessionID  *uuid.UUID        `json:"session_id,omitempty"`
	Metadata   map[string]string `json:"metadata,omitempty"`
}

// queryAudit returns events newest first. before is the cursor: the id of the last event
// of the previous page.
func (s *Server) queryAudit(q *request, before *uuid.UUID, limit int) ([]auditEvent, error) {
	query := q.r.URL.Query()
	args := []any{s.tenantID}
	where := "tenant_id=$1"
	add := func(clause string, value any) {
		args = append(args, value)
		where += fmt.Sprintf(" AND "+clause, len(args))
	}
	for name, clause := range map[string]string{"from": "occurred_at >= $%d", "to": "occurred_at < $%d"} {
		if raw := query.Get(name); raw != "" {
			t, err := time.Parse(time.RFC3339, raw)
			if err != nil {
				return nil, errField(name, "Not a valid time.")
			}
			add(clause, t)
		}
	}
	if raw := query.Get("event"); raw != "" {
		if len(raw) > 64 {
			return nil, errField("event", "At most 64 characters.")
		}
		add("event = $%d", raw)
	}
	if raw := query.Get("outcome"); raw != "" {
		if raw != "success" && raw != "failure" && raw != "denied" {
			return nil, errField("outcome", "Not an outcome.")
		}
		add("outcome = $%d", raw)
	}
	if raw := query.Get("actor_id"); raw != "" {
		id, err := uuid.Parse(raw)
		if err != nil {
			return nil, errField("actor_id", "Not a valid id.")
		}
		add("actor_id = $%d", id)
	}
	if before != nil {
		add("id < $%d", *before)
	}
	args = append(args, limit)
	rows, err := s.db.Query(q.ctx(), `SELECT id, event, outcome, occurred_at, actor_id, actor_name, device_id, device_name, session_id, metadata
		FROM audit_events WHERE `+where+fmt.Sprintf(" ORDER BY id DESC LIMIT $%d", len(args)), args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	items := []auditEvent{}
	for rows.Next() {
		var e auditEvent
		var meta []byte
		if err := rows.Scan(&e.ID, &e.Event, &e.Outcome, &e.OccurredAt, &e.ActorID, &e.ActorName, &e.DeviceID, &e.DeviceName, &e.SessionID, &meta); err != nil {
			return nil, err
		}
		if err := json.Unmarshal(meta, &e.Metadata); err != nil {
			return nil, err
		}
		items = append(items, e)
	}
	return items, rows.Err()
}

func (s *Server) listAudit(q *request) error {
	cursor, limit, err := q.page()
	if err != nil {
		return err
	}
	var before *uuid.UUID
	if cursor != uuid.Nil {
		before = &cursor
	}
	items, err := s.queryAudit(q, before, limit+1)
	if err != nil {
		return err
	}
	return q.json(http.StatusOK, pageOf(items, limit, func(e auditEvent) uuid.UUID { return e.ID }))
}

const auditExportMax = 10000

func (s *Server) exportAudit(q *request) error {
	// One more than fits, to know whether older events were left out.
	items, err := s.queryAudit(q, nil, auditExportMax+1)
	if err != nil {
		return err
	}
	truncated := len(items) > auditExportMax
	if truncated {
		items = items[:auditExportMax]
	}
	// The export is itself an audited action.
	if err := s.audit(q.ctx(), s.db, q.auditAs(auditEntry{Event: "audit.exported", Metadata: map[string]string{"rows": fmt.Sprint(len(items)), "truncated": fmt.Sprint(truncated)}})); err != nil {
		return err
	}
	q.w.Header().Set("X-Remvanta-Truncated", fmt.Sprint(truncated))
	q.w.Header().Set("Content-Type", "text/csv; charset=utf-8")
	q.w.Header().Set("Content-Disposition", `attachment; filename="remvanta-audit-`+s.now().UTC().Format("2006-01-02")+`.csv"`)
	w := csv.NewWriter(q.w)
	w.Write([]string{"time", "event", "outcome", "actor", "device", "session_id", "details"}) //nolint:errcheck
	for _, e := range items {
		keys := make([]string, 0, len(e.Metadata))
		for k := range e.Metadata {
			keys = append(keys, k)
		}
		sort.Strings(keys)
		details := make([]string, 0, len(keys))
		for _, k := range keys {
			details = append(details, k+"="+e.Metadata[k])
		}
		session := ""
		if e.SessionID != nil {
			session = e.SessionID.String()
		}
		w.Write([]string{e.OccurredAt.UTC().Format(time.RFC3339), csvSafe(e.Event), e.Outcome, csvSafe(e.ActorName), //nolint:errcheck
			csvSafe(e.DeviceName), session, csvSafe(strings.Join(details, "; "))})
	}
	if truncated {
		// Said in the file itself, where the person reading the timeline will see it.
		w.Write([]string{"", "export.truncated", "", "", "", "", //nolint:errcheck
			fmt.Sprintf("Only the newest %d matching events are in this file. Older ones were left out: export a shorter time range to get them.", auditExportMax)})
	}
	w.Flush()
	return w.Error()
}

// csvSafe stops a spreadsheet from running a cell as a formula. Names in the log come from
// people and devices, so a device called "=cmd|..." must stay text.
func csvSafe(value string) string {
	if value != "" && strings.ContainsRune("=+-@\t\r", rune(value[0])) {
		return "'" + value
	}
	return value
}
