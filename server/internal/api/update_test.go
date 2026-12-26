package api

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// The update of a server that is in use: its database is at an older schema, it is backed up
// first, and what RDP and VNC left in it is retired.

// oldServer is a database as 0.10.0 left it (schema 11), with computers of every kind.
type oldServer struct {
	t                                  *testing.T
	cfg                                Config
	db                                 *pgx.Conn
	tenant, user, policy, group        uuid.UUID
	rdp, vnc, removed, app             uuid.UUID
	openGateway, endedGateway, openApp uuid.UUID
	earlier                            uuid.UUID // an audit line from before
	secret                             string    // what the stored sign-in looks like in the database
}

const schemaOf010 = 11

func newOldServer(t *testing.T) *oldServer {
	t.Helper()
	o := &oldServer{t: t, cfg: emptyDatabase(t), secret: "sealed-sign-in-of-the-rdp-computer"}
	var err error
	if o.db, err = pgx.Connect(context.Background(), o.cfg.DatabaseURL); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { o.db.Close(context.Background()) })
	o.exec(`CREATE TABLE schema_migrations (version integer PRIMARY KEY, name text NOT NULL, applied_at timestamptz NOT NULL DEFAULT now())`)
	all, err := allMigrations()
	if err != nil {
		t.Fatal(err)
	}
	for _, m := range all {
		if m.version > schemaOf010 {
			continue
		}
		sql, err := migrationFiles.ReadFile("migrations/" + m.name)
		if err != nil {
			t.Fatal(err)
		}
		o.exec(string(sql))
		o.exec(`INSERT INTO schema_migrations (version, name) VALUES ($1, $2)`, m.version, m.name)
	}

	for _, id := range []*uuid.UUID{&o.tenant, &o.user, &o.policy, &o.group, &o.rdp, &o.vnc, &o.removed, &o.app, &o.openGateway, &o.endedGateway, &o.openApp, &o.earlier} {
		*id = uuid.Must(uuid.NewV7())
	}
	o.exec(`INSERT INTO tenants (id, name) VALUES ($1, 'Test Org')`, o.tenant)
	o.exec(`INSERT INTO users (id, tenant_id, username, role, status, password_hash) VALUES ($1, $2, 'owner', 'owner', 'active', $3)`,
		o.user, o.tenant, secure.HashPassword(ownerPassword, o.cfg.PasswordParams))
	o.exec(`INSERT INTO policies (id, tenant_id, name, allowed_capabilities, unattended_allowed, max_session_seconds, approval_timeout_seconds)
		VALUES ($1, $2, 'Standard', '{view,control}', true, 28800, 60)`, o.policy, o.tenant)
	o.exec(`INSERT INTO groups (id, tenant_id, name, policy_id) VALUES ($1, $2, 'Devices', $3)`, o.group, o.tenant, o.policy)
	remote := `INSERT INTO devices (id, tenant_id, group_id, name, platform, capabilities, connection, gateway_host, gateway_port, gateway_options, gateway_secret, revoked_at)
		VALUES ($1, $2, $3, $4, 'other', '{view,control,clipboard}', $5, '192.0.2.10', 3389, $6, $7, $8)`
	o.exec(remote, o.rdp, o.tenant, o.group, "Old RDP", "rdp", `{"security":"nla","ignore_certificate":true,"domain":"CORP"}`, []byte(o.secret), nil)
	o.exec(remote, o.vnc, o.tenant, o.group, "Old VNC", "vnc", `{"ignore_certificate":false}`, nil, nil)
	o.exec(remote, o.removed, o.tenant, o.group, "Removed RDP", "rdp", `{"security":"any","domain":"CORP"}`, []byte("another-sealed-sign-in"), time.Now().Add(-time.Hour))
	_, key := newKey(t)
	o.exec(`INSERT INTO devices (id, tenant_id, group_id, name, platform, agent_version, public_key, key_protection) VALUES ($1, $2, $3, 'Mac mini', 'macos', '0.10.0', $4, 'hardware')`,
		o.app, o.tenant, o.group, key)
	browser := uuid.Must(uuid.NewV7())
	_, key = newKey(t)
	o.exec(`INSERT INTO devices (id, tenant_id, name, platform, public_key, key_protection, viewer_user_id) VALUES ($1, $2, 'Browser', 'browser', $3, 'software', $4)`,
		browser, o.tenant, key, o.user)
	session := `INSERT INTO sessions (id, tenant_id, host_device_id, controller_device_id, user_id, state, requested_capabilities, offered_capabilities, granted_capabilities,
			policy_id, policy_revision, max_session_seconds, deadline_at, created_at, authorized_at, connected_at, ended_at, grant_expires_at, unattended, route, end_reason, end_detail)
		VALUES ($1, $2, $3, $4, $5, $6, '{view}', '{view}', '{view}', $7, 1, 28800, NULL, $8, $8, $8, $9, $10, true, $11, $12, $13)`
	begun := time.Now().Add(-90 * time.Second)
	o.exec(session, o.openGateway, o.tenant, o.rdp, nil, o.user, "CONNECTED", o.policy, begun, nil, begun.Add(8*time.Hour), "gateway", "", nil)
	o.exec(session, o.endedGateway, o.tenant, o.vnc, nil, o.user, "FAILED", o.policy, begun, begun, begun.Add(8*time.Hour), "gateway", "connection_failed", "sign_in_refused")
	o.exec(session, o.openApp, o.tenant, o.app, browser, o.user, "CONNECTED", o.policy, begun, nil, begun.Add(8*time.Hour), "direct", "", nil)
	o.exec(`INSERT INTO audit_events (id, tenant_id, event, outcome) VALUES ($1, $2, 'device.added', 'success')`, o.earlier, o.tenant)
	o.exec(`INSERT INTO idempotency_keys (user_id, key, request_hash, created_at) VALUES ($1, 'k', 'hash', now())`, o.user)
	return o
}

func (o *oldServer) exec(sql string, args ...any) {
	o.t.Helper()
	if _, err := o.db.Exec(context.Background(), sql, args...); err != nil {
		o.t.Fatal(err)
	}
}

func (o *oldServer) count(sql string, args ...any) int {
	o.t.Helper()
	var n int
	if err := o.db.QueryRow(context.Background(), sql, args...).Scan(&n); err != nil {
		o.t.Fatal(err)
	}
	return n
}

// start starts a server on the database and gives its error.
func (o *oldServer) start() error {
	s, err := New(context.Background(), o.cfg, slog.New(slog.NewTextHandler(io.Discard, nil)))
	if err == nil {
		s.Close()
	}
	return err
}

func (o *oldServer) backups() []string {
	o.t.Helper()
	items, err := listBackupFiles(o.cfg.DataDir)
	if err != nil {
		o.t.Fatal(err)
	}
	names := []string{}
	for _, item := range items {
		names = append(names, item.Name)
	}
	return names
}

// withoutTools replaces the backup by an empty file, for the tests that are not about what is
// in it: pg_dump may be missing or older than the test database. It gives the schema numbers
// the backups were asked for with.
func withoutTools(t *testing.T) *[]int {
	t.Helper()
	asked := &[]int{}
	saveBackup = func(_ context.Context, _, dataDir, kind string, schema int, now time.Time) (string, error) {
		*asked = append(*asked, schema)
		name := fmt.Sprintf("remvanta-%s-%s-%d.tar", kind, now.UTC().Format("20060102-150405"), len(*asked)+1)
		if err := os.MkdirAll(backupDir(dataDir), 0o700); err != nil {
			return "", err
		}
		return name, os.WriteFile(filepath.Join(backupDir(dataDir), name), nil, 0o600)
	}
	t.Cleanup(func() { saveBackup = SaveBackup })
	return asked
}

func needsPgDump(t *testing.T, dbURL string) {
	t.Helper()
	if _, err := exec.LookPath("pg_dump"); err != nil {
		t.Skip("pg_dump is not installed")
	}
	if err := exec.Command("pg_dump", "--schema-only", "--dbname="+dbURL).Run(); err != nil {
		t.Skip("this pg_dump cannot read the test database (older than the server?)")
	}
}

// retired checks that nothing of RDP and VNC is left but the history, and gives the harness
// and the signed-in owner.
func (o *oldServer) retired(hn *harness) *client {
	t := o.t
	t.Helper()
	if n := o.count(`SELECT count(*) FROM devices WHERE connection <> 'app' AND revoked_at IS NULL`); n != 0 {
		t.Fatalf("%d computers of RDP or VNC are still in use", n)
	}
	if n := o.count(`SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL OR gateway_options ? 'domain'`); n != 0 {
		t.Fatalf("%d stored sign-ins are left", n)
	}
	owner, _, _ := hn.owner()
	items := owner.do("GET", "/devices?app_only=true", nil, 200).body["items"].([]any)
	if len(items) != 1 || items[0].(map[string]any)["id"] != o.app.String() || items[0].(map[string]any)["connection"] != "app" {
		t.Fatalf("devices after the update: %v", items)
	}
	return owner
}

func TestRdpAndVncComputersAreRetired(t *testing.T) {
	o := newOldServer(t)
	asked := withoutTools(t)
	hn := startHarness(t, o.cfg)
	owner := o.retired(hn)
	if fmt.Sprint(*asked) != "[11]" {
		t.Fatalf("backups asked for with schema %v, want the old one, 11", *asked)
	}
	for _, id := range []uuid.UUID{o.rdp, o.vnc, o.removed} {
		owner.do("GET", "/devices/"+id.String(), nil, 404)
	}
	// One that was removed earlier keeps its own time and gets no second line in the log.
	if n := o.count(`SELECT count(*) FROM devices WHERE id=$1 AND revoked_at < now() - interval '50 minutes'`, o.removed); n != 1 {
		t.Fatal("a computer removed earlier was removed again")
	}
	if n := o.count(`SELECT count(*) FROM idempotency_keys`); n != 0 {
		t.Fatal("the hashes of old request bodies are still there")
	}

	// The open session is over, the others are as they were, and all can still be read.
	open := owner.do("GET", "/sessions/"+o.openGateway.String(), nil, 200).body
	if open["state"] != "REVOKED" || open["end_reason"] != "device_revoked" || open["ended_at"] == nil || open["route"] != "gateway" || open["device_name"] != "Old RDP" {
		t.Fatalf("the open RDP session: %v", open)
	}
	ended := owner.do("GET", "/sessions/"+o.endedGateway.String(), nil, 200).body
	if ended["state"] != "FAILED" || ended["end_detail"] != "sign_in_refused" {
		t.Fatalf("the ended VNC session: %v", ended)
	}
	if app := owner.do("GET", "/sessions/"+o.openApp.String(), nil, 200).body; app["state"] != "CONNECTED" {
		t.Fatalf("the app's session: %v", app)
	}
	if items := owner.do("GET", "/sessions?route=gateway", nil, 200).body["items"].([]any); len(items) != 2 {
		t.Fatalf("sessions in the history: %v", items)
	}

	// The log, oldest first: the session, then its computer, then the backup before them.
	var lines []string
	items := owner.do("GET", "/audit?limit=100", nil, 200).body["items"].([]any)
	last := o.earlier.String()
	for i := len(items) - 1; i >= 0; i-- {
		e := items[i].(map[string]any)
		id := e["id"].(string)
		if id == o.earlier.String() {
			if i != len(items)-1 {
				t.Fatal("a line of the update stands before what happened earlier")
			}
			continue
		}
		if id <= last || uuid.MustParse(id).Version() != 7 {
			t.Fatalf("audit id %s after %s", id, last)
		}
		last = id
		meta, _ := e["metadata"].(map[string]any)
		switch e["event"] {
		case "session.revoked":
			if e["session_id"] != o.openGateway.String() || e["device_id"] != o.rdp.String() || meta["route"] != "gateway" || meta["reason"] != "device_revoked" {
				t.Fatalf("the session's line: %v", e)
			}
			if s, _ := meta["connected_seconds"].(string); len(s) != 2 && len(s) != 3 {
				t.Fatalf("the session's line: %v", e)
			}
			lines = append(lines, "session")
		case "device.revoked":
			if meta["reason"] != "rdp_vnc_removed" || (meta["connection"] != "rdp" && meta["connection"] != "vnc") {
				t.Fatalf("a computer's line: %v", e)
			}
			lines = append(lines, "device")
		case "backup.created":
			if meta["kind"] != "update" || meta["file"] != o.backups()[0] {
				t.Fatalf("the backup's line: %v", e)
			}
			lines = append(lines, "backup")
		}
	}
	if fmt.Sprint(lines) != "[session device device backup]" {
		t.Fatalf("lines in the log: %v", lines)
	}

	// The next start has nothing to do.
	before := o.count(`SELECT count(*) FROM audit_events`)
	if err := o.start(); err != nil {
		t.Fatal(err)
	}
	if after := o.count(`SELECT count(*) FROM audit_events`); after != before || len(*asked) != 1 {
		t.Fatalf("a second start wrote %d lines and asked for %d backups", after-before, len(*asked)-1)
	}
}

func TestNothingOfRdpAndVncIsLeftInTheAPI(t *testing.T) {
	w := newWorld(t)
	hn := w.hn
	// Not in the contract any more, so not through do().
	body, _ := json.Marshal(map[string]any{"name": "PC", "group_id": w.group, "connection": "rdp", "host": "192.0.2.10"})
	req := httptest.NewRequest("POST", "/api/v1/devices", bytes.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	hn.h.ServeHTTP(rec, req)
	if rec.Code != 404 || !strings.Contains(rec.Body.String(), `"NOT_FOUND"`) {
		t.Fatalf("POST /devices: %d %s", rec.Code, rec.Body)
	}
	w.owner.do("PATCH", "/devices/"+w.host.dev.id, map[string]any{"host": "192.0.2.10"}, 400)
	w.owner.do("POST", "/sessions", map[string]any{"device_id": w.host.dev.id, "capabilities": []string{"view"},
		"credentials": map[string]any{"username": "a", "password": "b"}}, 400)
	w.owner.do("GET", "/devices?status=GATEWAY", nil, 400)
	// A page from before the update takes a computer without this word for an RDP one.
	if d := w.owner.do("PATCH", "/devices/"+w.host.dev.id, map[string]any{"name": "Office"}, 200).body; d["connection"] != "app" {
		t.Fatalf("device: %v", d)
	}

	// An older image that ran again on this database can have added one after the migration.
	id := uuid.Must(uuid.NewV7())
	if _, err := hn.s.db.Exec(context.Background(), `INSERT INTO devices (id, tenant_id, group_id, name, platform, connection, gateway_host, gateway_port, gateway_options)
		VALUES ($1, $2, $3, 'Late RDP', 'other', 'rdp', '192.0.2.10', 3389, '{}')`, id, hn.s.tenantID, w.group); err != nil {
		t.Fatal(err)
	}
	w.owner.do("GET", "/devices/"+id.String(), nil, 404)
	for _, item := range w.owner.do("GET", "/devices?app_only=true", nil, 200).body["items"].([]any) {
		if item.(map[string]any)["id"] == id.String() {
			t.Fatal("the late RDP computer is in the list")
		}
	}
	asking := *w.owner
	asking.bearer = w.ctrl.token
	if res := asking.do("POST", "/sessions", map[string]any{"device_id": id, "capabilities": []string{"view"}}, 404); res.code() != "NOT_FOUND" {
		t.Fatal(res.code())
	}
}

func TestAnUpdateIsBackedUpFirstAndTheBackupCanBeRestored(t *testing.T) {
	o := newOldServer(t)
	needsPgDump(t, o.cfg.DatabaseURL)
	// Three from earlier updates, and others that are not of this kind.
	if err := os.MkdirAll(backupDir(o.cfg.DataDir), 0o700); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"remvanta-update-20250101-000000.tar", "remvanta-update-20250201-000000.tar", "remvanta-update-20250301-000000.tar",
		"remvanta-auto-20240101-000000.tar", "remvanta-manual-20240101-000000.tar"} {
		if err := os.WriteFile(filepath.Join(backupDir(o.cfg.DataDir), name), nil, 0o600); err != nil {
			t.Fatal(err)
		}
	}
	hn := startHarness(t, o.cfg)
	owner := o.retired(hn)
	names := o.backups()
	if len(names) != 5 || !strings.HasPrefix(names[0], "remvanta-update-") || strings.Contains(strings.Join(names, " "), "update-20250101") {
		t.Fatalf("backups after the update: %v", names)
	}
	if first := owner.do("GET", "/backups", nil, 200).body["items"].([]any)[0].(map[string]any); first["kind"] != "update" || first["name"] != names[0] {
		t.Fatalf("the backup in the list: %v", first)
	}

	// It holds the database as it was, under the number the old version knows.
	path, dir := filepath.Join(backupDir(o.cfg.DataDir), names[0]), t.TempDir()
	file, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	manifest, err := ReadBackup(file, dir)
	if err != nil || manifest.Schema != schemaOf010 {
		t.Fatalf("manifest: %+v %v", manifest, err)
	}
	rows, err := exec.Command("pg_restore", "--data-only", "--table=devices", "--file=-", filepath.Join(dir, backupDatabase)).Output()
	if err != nil || !bytes.Contains(rows, []byte("Old RDP")) || !bytes.Contains(rows, []byte(fmt.Sprintf("%x", o.secret))) {
		t.Fatalf("the backup does not hold the computer as it was: %v\n%s", err, rows)
	}

	// Restored into this version it goes the same way again.
	hn.s.Close()
	o.db.Close(context.Background())
	again, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer again.Close()
	if _, err := StageRestore(again, o.cfg.DataDir); err != nil {
		t.Fatal(err)
	}
	if err := ApplyRestore(context.Background(), o.cfg.DatabaseURL, o.cfg.DataDir); err != nil {
		t.Fatal(err)
	}
	if o.db, err = pgx.Connect(context.Background(), o.cfg.DatabaseURL); err != nil {
		t.Fatal(err)
	}
	if n := o.count(`SELECT max(version) FROM schema_migrations`); n != schemaOf010 {
		t.Fatalf("the restored database is at %d", n)
	}
	o.retired(startHarness(t, o.cfg))
	if RestoreUnfinished(o.cfg.DataDir) {
		t.Fatal("the restore was not confirmed")
	}
}

func TestWithoutItsBackupAnUpdateChangesNothing(t *testing.T) {
	o := newOldServer(t)
	// No folder can be made where a file is. With or without pg_dump this fails.
	if err := os.WriteFile(backupDir(o.cfg.DataDir), nil, 0o600); err != nil {
		t.Fatal(err)
	}
	err := o.start()
	if err == nil || !strings.Contains(err.Error(), "the backup before the database update failed, so nothing was changed") {
		t.Fatalf("the server's answer: %v", err)
	}
	if n := o.count(`SELECT max(version) FROM schema_migrations`); n != schemaOf010 {
		t.Fatalf("the database is at %d", n)
	}
	if n := o.count(`SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL`); n != 2 {
		t.Fatal("a stored sign-in is gone")
	}
}

// `remvanta backup` can run while the update still waits. Its file must say what the database
// has, else the version before refuses to take it back.
func TestTheDatabasesOwnSchemaIsKnown(t *testing.T) {
	schema := func(cfg Config, want int) {
		t.Helper()
		if n, err := DatabaseSchema(context.Background(), cfg.DatabaseURL); err != nil || n != want {
			t.Fatalf("the database is at %d (%v), want %d", n, err, want)
		}
	}
	schema(emptyDatabase(t), SchemaVersion())
	o := newOldServer(t)
	withoutTools(t)
	schema(o.cfg, schemaOf010)
	if err := o.start(); err != nil {
		t.Fatal(err)
	}
	schema(o.cfg, SchemaVersion())
}

func TestANewServerMakesNoUpdateBackup(t *testing.T) {
	asked := withoutTools(t)
	hn := newHarness(t)
	if len(*asked) != 0 {
		t.Fatal("an empty database was backed up")
	}
	if items, err := listBackupFiles(hn.s.cfg.DataDir); err != nil || len(items) != 0 {
		t.Fatalf("backups: %v %v", items, err)
	}
}

// A container that cannot finish an update is started again and again. That must not fill the
// disk, and it must not push out the one backup from before the update.
func TestAFailedUpdateKeepsOnlyTheBackupThatCounts(t *testing.T) {
	o := newOldServer(t)
	asked := withoutTools(t)
	// The first step cannot run: nothing changed, so no backup is worth keeping.
	o.exec(`ALTER TABLE settings RENAME TO settings_gone`)
	for range 5 {
		if err := o.start(); err == nil || errors.Is(err, context.Canceled) {
			t.Fatalf("the update went on without its table: %v", err)
		}
	}
	if len(*asked) != 5 || len(o.backups()) != 0 {
		t.Fatalf("%d backups were made and these are left: %v", len(*asked), o.backups())
	}
	// The second step cannot run: the first one changed the database.
	o.exec(`ALTER TABLE settings_gone RENAME TO settings`)
	o.exec(`ALTER TABLE audit_events RENAME TO audit_gone`)
	for range 5 {
		if err := o.start(); err == nil {
			t.Fatal("the update went on without its table")
		}
	}
	kept := o.backups()
	if fmt.Sprint((*asked)[5:]) != "[11 12 12 12 12]" || len(kept) != 1 {
		t.Fatalf("asked for %v, left: %v", *asked, kept)
	}
	// The computers and their sign-ins are as they were: each step is all or nothing.
	if n := o.count(`SELECT count(*) FROM devices WHERE gateway_secret IS NOT NULL`); n != 2 {
		t.Fatal("a stored sign-in is gone")
	}
	o.exec(`ALTER TABLE audit_gone RENAME TO audit_events`)
	if err := o.start(); err != nil {
		t.Fatal(err)
	}
	if left := o.backups(); len(left) != 2 || left[1] != kept[0] {
		t.Fatalf("left after the update: %v, want %v among them", left, kept)
	}
}
