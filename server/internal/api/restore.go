package api

import (
	"bytes"
	"context"
	"encoding/json"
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
// the server.
//
// The database and the keys belong together: a database opened with other keys cannot read
// its own sealed values. So ApplyRestore first makes both replacements whole, beside the
// data in use: the dump is loaded into a second database and the keys are written into a
// second folder. Only then does it switch, and it writes down how far it is (restore/state):
//
//	switching  both replacements are ready; the switch has begun. A start that finds this
//	           finishes the switch: every step can be repeated.
//	switched   the switch is done. The old database and the old keys are still there. The
//	           server confirms the restore when it has started on the new pair
//	           (ConfirmRestore), which removes the old database. A start that finds this
//	           state means the server never got that far: the old pair is put back.
//
// A failure before "switching" leaves the old data untouched. The server refuses to start
// while a state file says the switch is unfinished.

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

const (
	restoreSwitching = "switching"
	restoreSwitched  = "switched"
)

// restoreState is what restore/state holds while a restore is being switched in.
type restoreState struct {
	Phase string `json:"phase"`
	// The folder the old keys are moved to, inside the data folder.
	OldSecrets string `json:"old_secrets"`
}

func restoreStatePath(dataDir string) string { return filepath.Join(dataDir, "restore", "state") }

func readRestoreState(dataDir string) (restoreState, bool, error) {
	var st restoreState
	data, err := os.ReadFile(restoreStatePath(dataDir))
	if errors.Is(err, fs.ErrNotExist) {
		return st, false, nil
	} else if err != nil {
		return st, false, err
	}
	if err := json.Unmarshal(data, &st); err != nil || (st.Phase != restoreSwitching && st.Phase != restoreSwitched) || st.OldSecrets == "" || st.OldSecrets != filepath.Base(st.OldSecrets) {
		return st, false, fmt.Errorf("restore/state cannot be read; the restore must be looked at by hand")
	}
	return st, true, nil
}

// writeRestoreState replaces the state file so that it is whole on disk before the next step.
func writeRestoreState(dataDir string, st restoreState) error {
	data, err := json.Marshal(st)
	if err != nil {
		return err
	}
	return writeFileSynced(restoreStatePath(dataDir), data)
}

func writeFileSynced(path string, data []byte) error {
	tmp := path + ".tmp"
	file, err := os.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o600)
	if err != nil {
		return err
	}
	if _, err = file.Write(data); err == nil {
		err = file.Sync()
	}
	if cerr := file.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		os.Remove(tmp) //nolint:errcheck
		return err
	}
	if err := os.Rename(tmp, path); err != nil {
		return err
	}
	return syncDir(filepath.Dir(path))
}

func syncDir(dir string) error {
	d, err := os.Open(dir)
	if err != nil {
		return err
	}
	defer d.Close()
	// Some systems cannot sync a folder; that is not a reason to fail.
	d.Sync() //nolint:errcheck
	return nil
}

// RestoreUnfinished reports whether a restore was begun and neither finished nor confirmed.
func RestoreUnfinished(dataDir string) bool {
	_, err := os.Stat(restoreStatePath(dataDir))
	return err == nil
}

// restoreInterrupt lets a test stop a restore after a named step, as a power cut would.
var restoreInterrupt = func(step string) error { return nil }

type restoreDB struct {
	conn                 *pgx.Conn
	target, staging, old string
}

func quoteName(name string) string { return pgx.Identifier{name}.Sanitize() }

func (d restoreDB) exists(ctx context.Context, name string) (bool, error) {
	var found bool
	err := d.conn.QueryRow(ctx, `SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname=$1)`, name).Scan(&found)
	return found, err
}

func (d restoreDB) exec(ctx context.Context, sql string) error {
	_, err := d.conn.Exec(ctx, sql)
	return err
}

func openRestoreDB(ctx context.Context, dbURL string) (restoreDB, *pgx.ConnConfig, error) {
	cfg, err := pgx.ParseConfig(dbURL)
	if err != nil {
		return restoreDB{}, nil, err
	}
	admin := cfg.Copy()
	admin.Database = "postgres"
	conn, err := pgx.ConnectConfig(ctx, admin)
	if err != nil {
		return restoreDB{}, nil, err
	}
	return restoreDB{conn: conn, target: cfg.Database, staging: cfg.Database + "_restoring", old: cfg.Database + "_before_restore"}, cfg, nil
}

// ApplyRestore replaces the database and the keys with the staged backup, or carries on
// with a restore that was interrupted. The server must not be running.
func ApplyRestore(ctx context.Context, dbURL, dataDir string) error {
	st, begun, err := readRestoreState(dataDir)
	if err != nil {
		return err
	}
	db, cfg, err := openRestoreDB(ctx, dbURL)
	if err != nil {
		// Nothing was tried: the staged backup stays, for the next start.
		return err
	}
	defer db.conn.Close(context.WithoutCancel(ctx)) //nolint:errcheck
	if begun && st.Phase == restoreSwitched {
		kept, err := db.exists(ctx, db.old)
		if err != nil {
			return err
		}
		if err := undoRestore(ctx, db, dataDir, st); err != nil {
			return err
		}
		if !kept {
			return nil
		}
		// The server never confirmed the new pair: it did not start on it.
		return fmt.Errorf("the server did not start on the restored data, so the data from before the restore was put back")
	}
	if !begun {
		if st, err = prepareRestore(ctx, db, cfg, dataDir); err != nil {
			return failRestore(dataDir, err)
		}
	}
	return switchRestore(ctx, db, dataDir, st)
}

// failRestore sets a restore that could not be prepared aside, so that the next start does
// not try it again. The data in use was not touched.
func failRestore(dataDir string, err error) error {
	pending := pendingDir(dataDir)
	// Keep the files for a look, out of the way, without the secrets and the dump.
	os.RemoveAll(filepath.Join(dataDir, "restore", "failed"))              //nolint:errcheck
	os.Rename(pending, filepath.Join(dataDir, "restore", "failed"))        //nolint:errcheck
	os.Remove(filepath.Join(dataDir, "restore", "failed", backupDatabase)) //nolint:errcheck
	for _, name := range secretFiles {
		os.Remove(filepath.Join(dataDir, "restore", "failed", name)) //nolint:errcheck
	}
	os.RemoveAll(filepath.Join(dataDir, "secrets.restoring")) //nolint:errcheck
	return err
}

// prepareRestore makes both replacements whole beside the data in use, then writes down
// that the switch begins. Nothing in use is touched here.
func prepareRestore(ctx context.Context, db restoreDB, cfg *pgx.ConnConfig, dataDir string) (restoreState, error) {
	var st restoreState
	pending := pendingDir(dataDir)
	tool, err := exec.LookPath("pg_restore")
	if err != nil {
		return st, ErrNoBackupTool
	}
	for _, sql := range []string{"DROP DATABASE IF EXISTS " + quoteName(db.staging) + " WITH (FORCE)", "CREATE DATABASE " + quoteName(db.staging)} {
		if err := db.exec(ctx, sql); err != nil {
			return st, err
		}
	}
	var stderr bytes.Buffer
	cmd := exec.CommandContext(ctx, tool, "--no-owner", "--no-privileges", "--exit-on-error", "--dbname="+db.staging, filepath.Join(pending, backupDatabase))
	cmd.Env = append(os.Environ(), "PGHOST="+cfg.Host, "PGPORT="+strconv.Itoa(int(cfg.Port)), "PGUSER="+cfg.User, "PGPASSWORD="+cfg.Password)
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		db.exec(ctx, "DROP DATABASE IF EXISTS "+quoteName(db.staging)+" WITH (FORCE)") //nolint:errcheck
		return st, fmt.Errorf("pg_restore: %w: %s", err, strings.TrimSpace(stderr.String()))
	}

	// The new keys folder: everything the current one holds, with the backup's keys in place.
	secrets, next := filepath.Join(dataDir, "secrets"), filepath.Join(dataDir, "secrets.restoring")
	if err := os.RemoveAll(next); err != nil {
		return st, err
	}
	if err := os.MkdirAll(next, 0o700); err != nil {
		return st, err
	}
	entries, err := os.ReadDir(secrets)
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return st, err
	}
	for _, e := range entries {
		if !e.Type().IsRegular() {
			continue
		}
		data, err := os.ReadFile(filepath.Join(secrets, e.Name()))
		if err != nil {
			return st, err
		}
		if err := writeFileSynced(filepath.Join(next, e.Name()), data); err != nil {
			return st, err
		}
	}
	for _, name := range secretFiles {
		data, err := os.ReadFile(filepath.Join(pending, name))
		if err != nil {
			return st, err
		}
		if err := writeFileSynced(filepath.Join(next, name), data); err != nil {
			return st, err
		}
	}
	// An old database kept by an earlier restore that was never confirmed is not ours to keep.
	if err := db.exec(ctx, "DROP DATABASE IF EXISTS "+quoteName(db.old)+" WITH (FORCE)"); err != nil {
		return st, err
	}
	st = restoreState{Phase: restoreSwitching, OldSecrets: "secrets.before-restore-" + time.Now().UTC().Format("20060102-150405.000")}
	if err := restoreInterrupt("prepared"); err != nil {
		return st, err
	}
	return st, writeRestoreState(dataDir, st)
}

// switchRestore moves the old pair aside and the new pair into place. Each step looks at
// what is there first, so the whole of it can be run again after an interruption.
func switchRestore(ctx context.Context, db restoreDB, dataDir string, st restoreState) error {
	if err := restoreInterrupt("state-written"); err != nil {
		return err
	}
	staged, err := db.exists(ctx, db.staging)
	if err != nil {
		return err
	}
	if staged {
		current, err := db.exists(ctx, db.target)
		if err != nil {
			return err
		}
		if current {
			if err := db.exec(ctx, "ALTER DATABASE "+quoteName(db.target)+" RENAME TO "+quoteName(db.old)); err != nil {
				return err
			}
		}
		if err := restoreInterrupt("old-database-aside"); err != nil {
			return err
		}
		if err := db.exec(ctx, "ALTER DATABASE "+quoteName(db.staging)+" RENAME TO "+quoteName(db.target)); err != nil {
			return err
		}
	}
	if err := restoreInterrupt("database-switched"); err != nil {
		return err
	}
	secrets, next, old := filepath.Join(dataDir, "secrets"), filepath.Join(dataDir, "secrets.restoring"), filepath.Join(dataDir, st.OldSecrets)
	if _, err := os.Stat(next); err == nil {
		if _, err := os.Stat(old); errors.Is(err, fs.ErrNotExist) {
			if err := os.Rename(secrets, old); err != nil && !errors.Is(err, fs.ErrNotExist) {
				return err
			}
		} else if err != nil {
			return err
		}
		if err := restoreInterrupt("old-keys-aside"); err != nil {
			return err
		}
		if err := os.Rename(next, secrets); err != nil {
			return err
		}
		if err := syncDir(dataDir); err != nil {
			return err
		}
	} else if !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	if err := restoreInterrupt("keys-switched"); err != nil {
		return err
	}
	st.Phase = restoreSwitched
	if err := writeRestoreState(dataDir, st); err != nil {
		return err
	}
	return os.RemoveAll(pendingDir(dataDir))
}

// undoRestore puts the pair from before the restore back. It can be run again.
func undoRestore(ctx context.Context, db restoreDB, dataDir string, st restoreState) error {
	kept, err := db.exists(ctx, db.old)
	if err != nil {
		return err
	}
	if !kept {
		// The old database is gone, so the server did start on the restored pair and was
		// stopped while it confirmed. There is nothing to go back to: the restored database
		// and its keys stay together, and the restore counts as done.
		os.RemoveAll(pendingDir(dataDir)) //nolint:errcheck
		return os.Remove(restoreStatePath(dataDir))
	}
	{
		if err := db.exec(ctx, "DROP DATABASE IF EXISTS "+quoteName(db.target)+" WITH (FORCE)"); err != nil {
			return err
		}
		if err := db.exec(ctx, "ALTER DATABASE "+quoteName(db.old)+" RENAME TO "+quoteName(db.target)); err != nil {
			return err
		}
	}
	secrets, old, refused := filepath.Join(dataDir, "secrets"), filepath.Join(dataDir, st.OldSecrets), filepath.Join(dataDir, "secrets.restore-undone")
	if _, err := os.Stat(old); err == nil {
		if err := os.RemoveAll(refused); err != nil {
			return err
		}
		if err := os.Rename(secrets, refused); err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
		if err := os.Rename(old, secrets); err != nil {
			return err
		}
		if err := os.RemoveAll(refused); err != nil {
			return err
		}
	} else if !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	if err := syncDir(dataDir); err != nil {
		return err
	}
	os.RemoveAll(pendingDir(dataDir)) //nolint:errcheck
	return os.Remove(restoreStatePath(dataDir))
}

// ConfirmRestore is called by a server that has started: its database and keys work
// together. It removes the database kept from before the restore. The old keys stay in
// their folder (secrets.before-restore-...), for the person to remove.
func ConfirmRestore(ctx context.Context, dbURL, dataDir string) error {
	st, begun, err := readRestoreState(dataDir)
	if err != nil || !begun {
		return err
	}
	if st.Phase != restoreSwitched {
		return errors.New("a restore was interrupted while it replaced the data; restart the container so that it can finish")
	}
	db, _, err := openRestoreDB(ctx, dbURL)
	if err != nil {
		return err
	}
	defer db.conn.Close(context.WithoutCancel(ctx)) //nolint:errcheck
	if err := db.exec(ctx, "DROP DATABASE IF EXISTS "+quoteName(db.old)+" WITH (FORCE)"); err != nil {
		return err
	}
	return os.Remove(restoreStatePath(dataDir))
}
