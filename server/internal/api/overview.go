package api

import (
	"context"
	"io"
	"io/fs"
	"net"
	"net/http"
	"path"
	"strings"
	"sync"
	"time"
)

// deviceBusySQL is true while the device hosts a granted session.
const deviceBusySQL = `EXISTS (SELECT 1 FROM sessions x WHERE x.host_device_id = d.id AND x.state IN ('AUTHORIZED','NEGOTIATING','CONNECTED','RECONNECTING'))`

// deviceStatusSQL is deviceStatus as SQL, for filtering and counting. cutoff is the
// placeholder of the time before which a last heartbeat means offline. A test checks that
// the two agree.
func deviceStatusSQL(cutoff string) string {
	return `(CASE WHEN d.connection <> 'app' THEN (CASE WHEN ` + deviceBusySQL + ` THEN 'BUSY' ELSE 'GATEWAY' END)
		WHEN d.last_seen_at IS NULL OR d.last_seen_at < ` + cutoff + ` THEN 'OFFLINE'
		WHEN ` + deviceBusySQL + ` THEN 'BUSY'
		WHEN d.readiness->>'screen' = 'denied' THEN 'NEEDS_PERMISSION' ELSE 'ONLINE' END)`
}

type overview struct {
	Devices struct {
		Online          int `json:"online"`
		Busy            int `json:"busy"`
		NeedsPermission int `json:"needs_permission"`
		Offline         int `json:"offline"`
		// Reached by RDP or VNC through the server: they report nothing, so they are neither.
		Gateway int `json:"gateway"`
	} `json:"devices"`
	Sessions struct {
		Active  int `json:"active"`
		Waiting int `json:"waiting"`
		Direct  int `json:"direct"`
		Relay   int `json:"relay"`
	} `json:"sessions"`
	Health *health `json:"health,omitempty"`
}

type health struct {
	Database string `json:"database"`
	Relay    string `json:"relay"`
}

// getOverview counts what the caller may see. Auditors get the device counts too: they are
// numbers, not devices. The app's own entry on a PC that the service shares is not counted.
func (s *Server) getOverview(q *request) error {
	var o overview
	role := q.sess.User.Role
	now := s.now()
	rows, err := s.db.Query(q.ctx(), `SELECT `+deviceStatusSQL("$4")+`, count(*) FROM devices d WHERE NOT d.app_only`+deviceVisible+` GROUP BY 1`,
		s.tenantID, seesAllDevices(role) || role == "auditor", q.sess.User.ID, now.Add(-offlineAfter))
	if err != nil {
		return err
	}
	defer rows.Close()
	for rows.Next() {
		var status string
		var n int
		if err := rows.Scan(&status, &n); err != nil {
			return err
		}
		switch status {
		case "ONLINE":
			o.Devices.Online = n
		case "BUSY":
			o.Devices.Busy = n
		case "NEEDS_PERMISSION":
			o.Devices.NeedsPermission = n
		case "GATEWAY":
			o.Devices.Gateway = n
		default:
			o.Devices.Offline = n
		}
	}
	if err := rows.Err(); err != nil {
		return err
	}
	if err := s.db.QueryRow(q.ctx(), `SELECT
			count(*) FILTER (WHERE s.state IN ('AUTHORIZED','NEGOTIATING','CONNECTED','RECONNECTING')),
			count(*) FILTER (WHERE s.state IN ('REQUESTED','AWAITING_APPROVAL')),
			count(*) FILTER (WHERE s.state IN ('CONNECTED','RECONNECTING') AND s.route = 'direct'),
			count(*) FILTER (WHERE s.state IN ('CONNECTED','RECONNECTING') AND s.route = 'relay')
		FROM sessions s WHERE s.tenant_id=$1 AND s.active AND ($2 OR s.user_id=$3)`,
		s.tenantID, sessionVisible(role), q.sess.User.ID).Scan(&o.Sessions.Active, &o.Sessions.Waiting, &o.Sessions.Direct, &o.Sessions.Relay); err != nil {
		return err
	}
	if role == "owner" || role == "admin" {
		// This request reached the database, so it is up. The relay is checked for real.
		o.Health = &health{Database: "ok", Relay: "unavailable"}
		if s.relayUp(q.ctx()) {
			o.Health.Relay = "ok"
		}
	}
	return q.json(http.StatusOK, o)
}

// relayProbe says whether something accepts connections on the relay's port in this
// container. The answer is kept for ten seconds.
type relayProbe struct {
	mu      sync.Mutex
	checked time.Time
	up      bool
}

func (p *relayProbe) check(ctx context.Context) bool {
	p.mu.Lock()
	defer p.mu.Unlock()
	if time.Since(p.checked) < 10*time.Second {
		return p.up
	}
	d := net.Dialer{Timeout: 500 * time.Millisecond}
	conn, err := d.DialContext(ctx, "tcp", "127.0.0.1:3478")
	if err == nil {
		conn.Close() //nolint:errcheck
	}
	p.checked, p.up = time.Now(), err == nil
	return p.up
}

// ---------------------------------------------------------------- the web console

var consoleTypes = map[string]string{
	".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8",
	".svg": "image/svg+xml", ".png": "image/png", ".ico": "image/x-icon", ".woff2": "font/woff2",
	".json": "application/json", ".txt": "text/plain; charset=utf-8", ".webmanifest": "application/manifest+json",
}

// serveConsole answers every path that is not the API. A file of the console is sent as it
// is. Any other path gets index.html, because the console does its own routing; a missing
// file with an extension is a 404, so a wrong script address never returns HTML.
func (s *Server) serveConsole(w http.ResponseWriter, r *http.Request) {
	setSecurityHeaders(w)
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
		return
	}
	name := strings.TrimPrefix(path.Clean("/"+r.URL.Path), "/")
	if name == "" {
		name = "index.html"
	}
	data, err := fs.ReadFile(s.console, name)
	if err != nil {
		if name != "index.html" && (path.Ext(name) != "" || strings.HasPrefix(name, "assets/")) {
			http.NotFound(w, r)
			return
		}
		name = "index.html"
		if data, err = fs.ReadFile(s.console, name); err != nil {
			w.Header().Set("Content-Type", "text/plain; charset=utf-8")
			io.WriteString(w, "Remvanta server "+Version+" is running. The web console is not part of this build.\n") //nolint:errcheck
			return
		}
	}
	contentType, ok := consoleTypes[path.Ext(name)]
	if !ok {
		contentType = "application/octet-stream"
	}
	w.Header().Set("Content-Type", contentType)
	if strings.HasPrefix(name, "assets/") {
		// The build puts a hash of the content in these names, so they never change.
		w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
	}
	if r.Method == http.MethodHead {
		return
	}
	w.Write(data) //nolint:errcheck
}
