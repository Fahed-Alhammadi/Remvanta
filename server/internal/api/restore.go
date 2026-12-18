package api

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
)

// Restoring has two steps, so that the running server never reads a half-restored
// database. StageRestore ("remvanta restore") checks the file and unpacks it into the data
// folder. ApplyRestore runs from the start script at the next start, before the relay and
// the server: it loads the dump into a new database, and only when that worked does it
// replace the old database and the keys. If it fails, the old data is untouched.

func pendingDir(dataDir string) string { return filepath.Join(dataDir, "restore", "pending") }

// RestorePending reports whether a restore is waiting for the next start.
func RestorePending(dataDir string) bool {
	_, err := os.Stat(filepath.Join(pendingDir(dataDir), backupManifest))
	return err == nil
}

// StageRestore checks a backup and leaves it ready to be applied at the next start.
func StageRestore(r io.Reader, dataDir string) (BackupManifest, error) {
	var manifest BackupManifest
	root := filepath.Join(dataDir, "restore")
	if err := os.MkdirAll(root, 0o700); err != nil {
		return manifest, err
	}
	tmp, err := os.MkdirTemp(root, ".incoming-*")
	if err != nil {
		return manifest, err
	}
	defer os.RemoveAll(tmp)
	if manifest, err = ReadBackup(r, tmp); err != nil {
		return manifest, err
	}
	if manifest.Schema > SchemaVersion() {
		return manifest, fmt.Errorf("this backup was made by a newer Remvanta (%s). Update the server first, then restore", manifest.Version)
	}
	if err := os.RemoveAll(pendingDir(dataDir)); err != nil {
		return manifest, err
	}
	return manifest, os.Rename(tmp, pendingDir(dataDir))
}

// ApplyRestore replaces the database and the keys with the staged backup. The server must
// not be running.
func ApplyRestore(ctx context.Context, dbURL, dataDir string) error {
	pending := pendingDir(dataDir)
	fail := func(err error) error {
		// Keep the files for a look, out of the way, so the next start does not try again.
		os.RemoveAll(filepath.Join(dataDir, "restore", "failed"))              //nolint:errcheck
		os.Rename(pending, filepath.Join(dataDir, "restore", "failed"))        //nolint:errcheck
		os.Remove(filepath.Join(dataDir, "restore", "failed", backupDatabase)) //nolint:errcheck
		for _, name := range secretFiles {
			os.Remove(filepath.Join(dataDir, "restore", "failed", name)) //nolint:errcheck
		}
		return err
	}
	tool, err := exec.LookPath("pg_restore")
	if err != nil {
		return fail(ErrNoBackupTool)
	}
	cfg, err := pgx.ParseConfig(dbURL)
	if err != nil {
		return fail(err)
	}
	target, staging := cfg.Database, cfg.Database+"_restoring"
	admin := cfg.Copy()
	admin.Database = "postgres"
	conn, err := pgx.ConnectConfig(ctx, admin)
	if err != nil {
		return fail(err)
	}
	defer conn.Close(context.WithoutCancel(ctx)) //nolint:errcheck
	quote := func(name string) string { return pgx.Identifier{name}.Sanitize() }
	for _, sql := range []string{"DROP DATABASE IF EXISTS " + quote(staging) + " WITH (FORCE)", "CREATE DATABASE " + quote(staging)} {
		if _, err := conn.Exec(ctx, sql); err != nil {
			return fail(err)
		}
	}
	var stderr bytes.Buffer
	cmd := exec.CommandContext(ctx, tool, "--no-owner", "--no-privileges", "--exit-on-error", "--dbname="+staging, filepath.Join(pending, backupDatabase))
	cmd.Env = append(os.Environ(), "PGHOST="+cfg.Host, "PGPORT="+strconv.Itoa(int(cfg.Port)), "PGUSER="+cfg.User, "PGPASSWORD="+cfg.Password)
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		conn.Exec(ctx, "DROP DATABASE IF EXISTS "+quote(staging)+" WITH (FORCE)") //nolint:errcheck
		return fail(fmt.Errorf("pg_restore: %w: %s", err, strings.TrimSpace(stderr.String())))
	}

	// From here on the old data is replaced. The old keys are kept beside the new ones.
	for _, sql := range []string{"DROP DATABASE IF EXISTS " + quote(target) + " WITH (FORCE)", "ALTER DATABASE " + quote(staging) + " RENAME TO " + quote(target)} {
		if _, err := conn.Exec(ctx, sql); err != nil {
			return fail(err)
		}
	}
	secrets := filepath.Join(dataDir, "secrets")
	if err := os.MkdirAll(secrets, 0o700); err != nil {
		return err
	}
	old := filepath.Join(dataDir, "secrets.before-restore-"+time.Now().UTC().Format("20060102-150405"))
	for _, name := range secretFiles {
		data, err := os.ReadFile(filepath.Join(pending, name))
		if err != nil {
			return err
		}
		if previous, err := os.ReadFile(filepath.Join(secrets, name)); err == nil && !bytes.Equal(previous, data) {
			if err := os.MkdirAll(old, 0o700); err != nil {
				return err
			}
			if err := os.WriteFile(filepath.Join(old, name), previous, 0o600); err != nil {
				return err
			}
		} else if err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
		if err := os.WriteFile(filepath.Join(secrets, name), data, 0o600); err != nil {
			return err
		}
	}
	return os.RemoveAll(pending)
}
