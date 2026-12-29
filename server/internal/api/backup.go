package api

import (
	"archive/tar"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
)

// A backup is one tar file: the database (pg_dump's custom format) and the server's keys.
// With both, a new container becomes the old server. The file is as sensitive as the data
// volume itself and is written for the server's user only.
//
// Backups are made by the running server (on a timer, or from the console), by a new version
// before it changes the database, and by "remvanta backup". Restoring is "remvanta restore", which only stages the file; the
// start script applies it before the server starts, so nothing reads a half-restored
// database.

const (
	backupFormat   = 1
	backupDatabase = "database.dump"
	backupManifest = "manifest.json"
)

var secretFiles = []string{"master.key", "signing.key", "turn.secret"}

// BackupManifest describes a backup file.
type BackupManifest struct {
	Format    int       `json:"format"`
	Version   string    `json:"version"`
	Schema    int       `json:"schema"`
	CreatedAt time.Time `json:"created_at"`
}

type backupInfo struct {
	Name      string    `json:"name"`
	Kind      string    `json:"kind"`
	SizeBytes int64     `json:"size_bytes"`
	CreatedAt time.Time `json:"created_at"`
}

// updateBackup is the kind of backup a new version makes before it changes the database.
// The newest three are kept.
const (
	updateBackup      = "update"
	updateBackupsKept = 3
)

// A second backup of the same kind in the same second gets "-2" (and so on) after the time.
var backupName = regexp.MustCompile(`^remvanta-(auto|manual|update)-(\d{8}-\d{6})(?:-(\d{1,4}))?\.tar$`)

// ErrNoBackupTool means pg_dump or pg_restore is not installed. The image has both.
var ErrNoBackupTool = errors.New("the PostgreSQL client tools are not installed")

// WriteBackup writes a backup of the database at dbURL and the keys under dataDir to w.
func WriteBackup(ctx context.Context, dbURL, dataDir string, schema int, now time.Time, w io.Writer) error {
	tool, err := exec.LookPath("pg_dump")
	if err != nil {
		return ErrNoBackupTool
	}
	dump, err := os.CreateTemp(dataDir, ".dump-*")
	if err != nil {
		return err
	}
	defer os.Remove(dump.Name())
	defer dump.Close()
	var stderr bytes.Buffer
	cmd := exec.CommandContext(ctx, tool, "--format=custom", "--no-owner", "--no-privileges", "--dbname="+dbURL)
	cmd.Stdout, cmd.Stderr = dump, &stderr
	if err := cmd.Run(); err != nil {
		return fmt.Errorf("pg_dump: %w: %s", err, strings.TrimSpace(stderr.String()))
	}
	info, err := dump.Stat()
	if err != nil {
		return err
	}
	size := info.Size()
	if _, err := dump.Seek(0, io.SeekStart); err != nil {
		return err
	}

	tw := tar.NewWriter(w)
	add := func(name string, data []byte) error {
		if err := tw.WriteHeader(&tar.Header{Name: name, Mode: 0o600, Size: int64(len(data)), ModTime: now}); err != nil {
			return err
		}
		_, err := tw.Write(data)
		return err
	}
	manifest, _ := json.Marshal(BackupManifest{Format: backupFormat, Version: Version, Schema: schema, CreatedAt: now.UTC()})
	if err := add(backupManifest, manifest); err != nil {
		return err
	}
	for _, name := range secretFiles {
		data, err := os.ReadFile(filepath.Join(dataDir, "secrets", name))
		if err != nil {
			return err
		}
		if err := add("secrets/"+name, data); err != nil {
			return err
		}
	}
	if err := tw.WriteHeader(&tar.Header{Name: backupDatabase, Mode: 0o600, Size: size, ModTime: now}); err != nil {
		return err
	}
	if _, err := io.Copy(tw, dump); err != nil {
		return err
	}
	return tw.Close()
}

// ReadBackup checks a backup and unpacks it into dir (which must exist and be private).
// It refuses anything that is not exactly the files a backup holds.
func ReadBackup(r io.Reader, dir string) (BackupManifest, error) {
	var manifest BackupManifest
	seen := map[string]bool{}
	allowed := map[string]int64{backupManifest: 64 << 10, backupDatabase: 1 << 40}
	for _, name := range secretFiles {
		allowed["secrets/"+name] = 4 << 10
	}
	tr := tar.NewReader(r)
	for {
		header, err := tr.Next()
		if errors.Is(err, io.EOF) {
			break
		} else if err != nil {
			return manifest, fmt.Errorf("not a Remvanta backup: %w", err)
		}
		limit, ok := allowed[header.Name]
		if !ok || header.Typeflag != tar.TypeReg || seen[header.Name] || header.Size > limit {
			return manifest, fmt.Errorf("not a Remvanta backup: unexpected entry %q", header.Name)
		}
		seen[header.Name] = true
		out, err := os.OpenFile(filepath.Join(dir, filepath.Base(header.Name)), os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
		if err != nil {
			return manifest, err
		}
		_, err = io.Copy(out, io.LimitReader(tr, limit))
		if cerr := out.Close(); err == nil {
			err = cerr
		}
		if err != nil {
			return manifest, err
		}
	}
	for name := range allowed {
		if !seen[name] {
			return manifest, fmt.Errorf("not a Remvanta backup: %s is missing", name)
		}
	}
	raw, err := os.ReadFile(filepath.Join(dir, backupManifest))
	if err != nil {
		return manifest, err
	}
	if err := json.Unmarshal(raw, &manifest); err != nil || manifest.Format != backupFormat {
		return manifest, errors.New("not a Remvanta backup: unknown format")
	}
	return manifest, nil
}

// SchemaVersion is the number of the newest migration this server knows.
func SchemaVersion() int {
	entries, _ := migrationFiles.ReadDir("migrations")
	newest := 0
	for _, e := range entries {
		var n int
		fmt.Sscanf(e.Name(), "%d_", &n) //nolint:errcheck
		newest = max(newest, n)
	}
	return newest
}

// DatabaseSchema is the number of the newest migration the database at dbURL has. It is behind
// SchemaVersion while an update waits for its backup, or cannot finish.
func DatabaseSchema(ctx context.Context, dbURL string) (int, error) {
	conn, err := pgx.Connect(ctx, dbURL)
	if err != nil {
		return 0, fmt.Errorf("database: %w", err)
	}
	defer conn.Close(context.WithoutCancel(ctx)) //nolint:errcheck
	var known bool
	if err := conn.QueryRow(ctx, `SELECT to_regclass('schema_migrations') IS NOT NULL`).Scan(&known); err != nil {
		return 0, err
	}
	if !known {
		return SchemaVersion(), nil // nothing in it yet
	}
	var have int
	err = conn.QueryRow(ctx, `SELECT COALESCE(max(version), 0) FROM schema_migrations`).Scan(&have)
	return have, err
}

func backupDir(dataDir string) string { return filepath.Join(dataDir, "backups") }

// SaveBackup writes a backup file into the data folder and returns its name. schema is the
// number of the newest migration the database has: a server that knows fewer refuses the file.
func SaveBackup(ctx context.Context, dbURL, dataDir, kind string, schema int, now time.Time) (string, error) {
	dir := backupDir(dataDir)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return "", err
	}
	base := "remvanta-" + kind + "-" + now.UTC().Format("20060102-150405")
	tmp, err := os.CreateTemp(dir, ".partial-*")
	if err != nil {
		return "", err
	}
	defer os.Remove(tmp.Name())
	err = WriteBackup(ctx, dbURL, dataDir, schema, now, tmp)
	if cerr := tmp.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return "", err
	}
	// Published under a name that is free, without ever replacing a file: a link fails when
	// the name is taken, also when another command took it a moment ago.
	for n := 1; n <= 9999; n++ {
		name := base + ".tar"
		if n > 1 {
			name = base + "-" + strconv.Itoa(n) + ".tar"
		}
		err := os.Link(tmp.Name(), filepath.Join(dir, name))
		if err == nil {
			return name, nil
		}
		if errors.Is(err, fs.ErrExist) {
			continue
		}
		// A file system without links: take the name with a new empty file (which fails when
		// the name is taken), then move the backup onto that file of our own.
		holder, herr := os.OpenFile(filepath.Join(dir, name), os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
		if errors.Is(herr, fs.ErrExist) {
			continue
		} else if herr != nil {
			return "", herr
		}
		holder.Close() //nolint:errcheck
		return name, os.Rename(tmp.Name(), filepath.Join(dir, name))
	}
	return "", errors.New("too many backups were made in the same second")
}

// saveBackup is SaveBackup. A test replaces it where the PostgreSQL tools are missing.
var saveBackup = SaveBackup

// backupBeforeMigrating saves the database as the version before this one left it, with that
// version's schema number, so that its image takes the file back. Without this backup the
// update does not begin: what a migration erases cannot be had back in another way.
func (s *Server) backupBeforeMigrating(ctx context.Context, have int) (string, error) {
	s.log.Info("making a backup before the database update", "schema", have)
	name, err := saveBackup(ctx, s.cfg.DatabaseURL, s.cfg.DataDir, updateBackup, have, s.now())
	if err != nil {
		return "", fmt.Errorf("the backup before the database update failed, so nothing was changed: %w", err)
	}
	s.log.Info("made a backup before the database update", "file", name)
	return name, nil
}

// removeOldBackups removes the backups of one kind beyond the newest ones to keep.
func removeOldBackups(dataDir, kind string, keep int) error {
	items, err := listBackupFiles(dataDir)
	if err != nil {
		return err
	}
	items = slices.DeleteFunc(items, func(b backupInfo) bool { return b.Kind != kind })
	for _, old := range items[min(len(items), keep):] {
		if err := os.Remove(filepath.Join(backupDir(dataDir), old.Name)); err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
	}
	return nil
}

func listBackupFiles(dataDir string) ([]backupInfo, error) {
	entries, err := os.ReadDir(backupDir(dataDir))
	if errors.Is(err, fs.ErrNotExist) {
		return []backupInfo{}, nil
	} else if err != nil {
		return nil, err
	}
	out := []backupInfo{}
	for _, e := range entries {
		m := backupName.FindStringSubmatch(e.Name())
		info, err := e.Info()
		if m == nil || err != nil || !info.Mode().IsRegular() {
			continue
		}
		created, err := time.Parse("20060102-150405", m[2])
		if err != nil {
			continue
		}
		out = append(out, backupInfo{Name: e.Name(), Kind: m[1], SizeBytes: info.Size(), CreatedAt: created})
	}
	// Newest first; of two made in the same second, the later one ("-2") first.
	sort.Slice(out, func(i, j int) bool {
		if !out[i].CreatedAt.Equal(out[j].CreatedAt) {
			return out[i].CreatedAt.After(out[j].CreatedAt)
		}
		if len(out[i].Name) != len(out[j].Name) {
			return len(out[i].Name) > len(out[j].Name)
		}
		return out[i].Name > out[j].Name
	})
	return out, nil
}

func (s *Server) listBackups(q *request) error {
	items, err := listBackupFiles(s.cfg.DataDir)
	if err != nil {
		return err
	}
	_, toolErr := exec.LookPath("pg_dump")
	return q.json(http.StatusOK, map[string]any{"items": items, "next_cursor": nil, "available": toolErr == nil, "folder": "backups"})
}

func (s *Server) createBackup(q *request) error {
	if err := q.requireRecent(); err != nil {
		return err
	}
	s.backupMu.Lock()
	defer s.backupMu.Unlock()
	now := s.now()
	name, err := SaveBackup(q.ctx(), s.cfg.DatabaseURL, s.cfg.DataDir, "manual", SchemaVersion(), now)
	if errors.Is(err, ErrNoBackupTool) {
		return &apiError{Status: http.StatusServiceUnavailable, Code: "BACKUP_UNAVAILABLE", Message: "This server cannot make backups: the PostgreSQL tools are missing."}
	} else if err != nil {
		return err
	}
	if err := s.audit(q.ctx(), s.db, q.auditAs(auditEntry{Event: "backup.created", Metadata: map[string]string{"file": name, "kind": "manual"}})); err != nil {
		return err
	}
	items, err := listBackupFiles(s.cfg.DataDir)
	if err != nil {
		return err
	}
	for _, item := range items {
		if item.Name == name {
			return q.json(http.StatusCreated, item)
		}
	}
	return errors.New("the backup was written but cannot be found")
}

// deleteBackup removes one backup file for good. Only a name that this server gives a backup is taken, so
// nothing else in the data folder can be reached with it.
func (s *Server) deleteBackup(q *request) error {
	if err := q.requireRecent(); err != nil {
		return err
	}
	name := q.r.PathValue("name")
	m := backupName.FindStringSubmatch(name)
	if m == nil {
		return errNotFound
	}
	s.backupMu.Lock()
	defer s.backupMu.Unlock()
	path := filepath.Join(backupDir(s.cfg.DataDir), name)
	if info, err := os.Lstat(path); errors.Is(err, fs.ErrNotExist) || err == nil && !info.Mode().IsRegular() {
		return errNotFound
	} else if err != nil {
		return err
	}
	// First under a name that no list shows, so that it can come back when the line in the audit log is not kept.
	aside := filepath.Join(backupDir(s.cfg.DataDir), ".deleted-"+name)
	if err := os.Rename(path, aside); err != nil {
		return err
	}
	if err := s.tx(q.ctx(), func(tx pgx.Tx) error {
		if err := q.stillSignedIn(tx); err != nil {
			return err
		}
		return s.audit(q.ctx(), tx, q.auditAs(auditEntry{Event: "backup.deleted", Metadata: map[string]string{"file": name, "kind": m[1]}}))
	}); err != nil {
		return errors.Join(err, os.Rename(aside, path))
	}
	if err := os.Remove(aside); err != nil {
		return err
	}
	return q.noContent()
}

// automaticBackup makes the daily backup when it is due and removes automatic backups
// beyond the number to keep. Backups made by hand are never removed, and those made before
// a database update have a number of their own.
func (s *Server) automaticBackup(ctx context.Context) error {
	st := s.set()
	if !st.Backup.Automatic {
		return nil
	}
	if _, err := exec.LookPath("pg_dump"); err != nil {
		return nil
	}
	s.backupMu.Lock()
	defer s.backupMu.Unlock()
	items, err := listBackupFiles(s.cfg.DataDir)
	if err != nil {
		return err
	}
	now := s.now()
	var automatic []backupInfo
	for _, item := range items {
		if item.Kind == "auto" {
			automatic = append(automatic, item)
		}
	}
	if len(automatic) == 0 || now.Sub(automatic[0].CreatedAt) >= 24*time.Hour {
		name, err := SaveBackup(ctx, s.cfg.DatabaseURL, s.cfg.DataDir, "auto", SchemaVersion(), now)
		if err != nil {
			if aerr := s.audit(ctx, s.db, auditEntry{Event: "backup.created", Outcome: "failure", ActorName: "server", Metadata: map[string]string{"kind": "auto"}}); aerr != nil {
				return aerr
			}
			return err
		}
		if err := s.audit(ctx, s.db, auditEntry{Event: "backup.created", Outcome: "success", ActorName: "server", Metadata: map[string]string{"file": name, "kind": "auto"}}); err != nil {
			return err
		}
	}
	return removeOldBackups(s.cfg.DataDir, "auto", st.Backup.Keep)
}
