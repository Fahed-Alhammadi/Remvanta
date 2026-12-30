// Package api is the Remvanta server: its HTTP interface and the database work behind it.
package api

import (
	"context"
	"crypto/ed25519"
	"crypto/x509"
	"embed"
	"encoding/hex"
	"errors"
	"fmt"
	"io/fs"
	"log/slog"
	"net"
	"net/netip"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/google/uuid"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/console"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/secure"
)

// Version is set at build time with -ldflags.
var Version = "dev"

// AppVersions names the newest app of each system that was out when this server was built, such as
// "windows=0.17.1 macos=0.17.0 linux=0.17.0", or nothing in a build by hand. Each has a number of its own (docs/adr/0026).
// The web page says with it which computers run an older app.
var AppVersions = ""

// apps is AppVersions by system.
func apps() map[string]string {
	known := map[string]string{"windows": "", "macos": "", "linux": ""}
	for _, one := range strings.Fields(AppVersions) {
		if system, version, ok := strings.Cut(one, "="); ok {
			if _, is := known[system]; is {
				known[system] = version
			}
		}
	}
	return known
}

const (
	protocolVersion    = 1
	minProtocolVersion = 1

	mfaPendingTTL     = 10 * time.Minute
	enrollmentTTL     = 10 * time.Minute
	invitationTTL     = 24 * time.Hour
	challengeTTL      = 60 * time.Second
	deviceTokenTTL    = 10 * time.Minute
	heartbeatInterval = 15 * time.Second
	offlineAfter      = 45 * time.Second
	minPasswordLength = 12
)

// Config is everything the server reads from its environment.
type Config struct {
	Listen         string
	DatabaseURL    string
	DataDir        string
	PublicURL      string // optional: the HTTPS address people use, for origin checks
	Organization   string
	AdminUsername  string
	AdminPassword  string
	TrustedProxies []netip.Prefix
	RelayHost      string // optional: the name or address endpoints use to reach the relay
	RelayTLS       bool   // the relay also listens with TLS on 5349 (set by docker/run.sh when it has a certificate)
	PasswordParams secure.PasswordParams
}

// ConfigFromEnv reads the configuration. Only the database URL is required.
func ConfigFromEnv() (Config, error) {
	cfg := Config{
		Listen:         envOr("REMVANTA_LISTEN", ":8080"),
		DatabaseURL:    os.Getenv("REMVANTA_DATABASE_URL"),
		DataDir:        envOr("REMVANTA_DATA_DIR", "/data"),
		PublicURL:      strings.TrimRight(os.Getenv("REMVANTA_PUBLIC_URL"), "/"),
		Organization:   envOr("REMVANTA_ORGANIZATION", "Remvanta"),
		RelayHost:      os.Getenv("REMVANTA_RELAY_HOST"),
		RelayTLS:       os.Getenv("REMVANTA_RELAY_TLS") == "1",
		AdminUsername:  strings.ToLower(strings.TrimSpace(os.Getenv("REMVANTA_ADMIN_USERNAME"))),
		AdminPassword:  os.Getenv("REMVANTA_ADMIN_PASSWORD"),
		PasswordParams: secure.DefaultPasswordParams,
	}
	if cfg.DatabaseURL == "" {
		return cfg, errors.New("REMVANTA_DATABASE_URL is not set")
	}
	for _, part := range strings.FieldsFunc(os.Getenv("REMVANTA_TRUSTED_PROXIES"), func(r rune) bool { return r == ',' || r == ' ' }) {
		prefix, err := netip.ParsePrefix(part)
		if err != nil {
			addr, err2 := netip.ParseAddr(part)
			if err2 != nil {
				return cfg, fmt.Errorf("REMVANTA_TRUSTED_PROXIES: %q is not an address or a CIDR range", part)
			}
			prefix = netip.PrefixFrom(addr, addr.BitLen())
		}
		cfg.TrustedProxies = append(cfg.TrustedProxies, prefix)
	}
	return cfg, nil
}

func envOr(name, fallback string) string {
	if v := os.Getenv(name); v != "" {
		return v
	}
	return fallback
}

// Server holds the shared state of the running server.
type Server struct {
	cfg      Config
	db       *pgxpool.Pool
	log      *slog.Logger
	sealer   *secure.Sealer
	tenantID uuid.UUID
	limiter  *limiter
	hub      *hub
	tunnels  tunnels
	joins    joins
	console  fs.FS
	relayUp  func(context.Context) bool
	// mailing holds a place for each email that is on its way without anyone waiting for it. mailRoots is nil
	// outside tests: the system's authorities.
	mailing   chan struct{}
	mailRoots *x509.CertPool
	// settings is the copy of the console's settings in force now. backupMu keeps two
	// backups from running at once.
	settings atomic.Pointer[settings]
	backupMu sync.Mutex
	lastKeep time.Time
	// signingKey signs session grants. turnSecret is shared with coturn to make relay credentials.
	signingKey ed25519.PrivateKey
	turnSecret []byte
	now        func() time.Time
	// dummyHash is verified when a sign-in names an unknown user, so that case takes as
	// long as a wrong password and the two cannot be told apart by timing.
	dummyHash string
}

// publicSigningKey is the half of the signing key that computers know this server by.
func (s *Server) publicSigningKey() []byte { return s.signingKey.Public().(ed25519.PublicKey) }

// New connects to the database, applies migrations and makes sure the first records exist.
func New(ctx context.Context, cfg Config, log *slog.Logger) (*Server, error) {
	// A restore that stopped halfway through replacing the data must be finished first (the
	// start script does that): a database and keys that do not belong together are not served.
	if st, begun, err := readRestoreState(cfg.DataDir); err != nil {
		return nil, err
	} else if begun && st.Phase != restoreSwitched {
		return nil, errors.New("a restore was interrupted while it replaced the data; restart the container so that it can finish")
	}
	pool, err := pgxpool.New(ctx, cfg.DatabaseURL)
	if err != nil {
		return nil, fmt.Errorf("database: %w", err)
	}
	s := &Server{cfg: cfg, db: pool, log: log, hub: newHub(), tunnels: tunnels{open: map[uuid.UUID]*tunnelPair{}}, joins: joins{all: map[uuid.UUID]*joinRequest{}}, now: time.Now,
		console: console.Files(), relayUp: (&relayProbe{}).check, mailing: make(chan struct{}, 4)}
	defaults := s.defaultSettings()
	s.settings.Store(&defaults)
	s.limiter = newLimiter(func() (int, time.Duration) {
		st := s.set()
		return st.Security.SignInAttempts, time.Duration(st.Security.SignInWindowMinutes) * time.Minute
	})
	key, err := loadOrCreateKey(filepath.Join(cfg.DataDir, "secrets", "master.key"))
	if err != nil {
		pool.Close()
		return nil, err
	}
	if s.sealer, err = secure.NewSealer(key); err != nil {
		pool.Close()
		return nil, err
	}
	seed, err := loadOrCreateKey(filepath.Join(cfg.DataDir, "secrets", "signing.key"))
	if err != nil {
		pool.Close()
		return nil, err
	}
	s.signingKey = ed25519.NewKeyFromSeed(seed)
	// In the image the start script creates this file before coturn starts, as 64 hex
	// characters. Outside the image (tests, development) it is created here.
	if s.turnSecret, err = loadOrCreateText(filepath.Join(cfg.DataDir, "secrets", "turn.secret")); err != nil {
		pool.Close()
		return nil, err
	}
	// After the keys: the backup before a database update holds them too.
	backup, err := s.migrate(ctx)
	if err != nil {
		pool.Close()
		return nil, fmt.Errorf("migrations: %w", err)
	}
	s.dummyHash = secure.HashPassword(secure.NewToken(), cfg.PasswordParams)
	if err := s.bootstrap(ctx); err != nil {
		pool.Close()
		return nil, fmt.Errorf("first start: %w", err)
	}
	if backup != "" {
		if err := s.audit(ctx, s.db, auditEntry{Event: "backup.created", Outcome: "success", ActorName: "server", Metadata: map[string]string{"file": backup, "kind": updateBackup}}); err != nil {
			pool.Close()
			return nil, err
		}
	}
	if err := s.loadSettings(ctx, s.db); err != nil {
		pool.Close()
		return nil, fmt.Errorf("settings: %w", err)
	}
	// Started on a restored database and its keys: the restore is done, the old database can go.
	if err := ConfirmRestore(ctx, cfg.DatabaseURL, cfg.DataDir); err != nil {
		pool.Close()
		return nil, fmt.Errorf("restore: %w", err)
	}
	return s, nil
}

func (s *Server) Close() { s.db.Close() }

// loadOrCreateKey reads the key that seals secrets in the database, creating it on first
// start. Nobody has to supply it; losing it means TOTP secrets must be set up again.
func loadOrCreateKey(path string) ([]byte, error) {
	if key, err := os.ReadFile(path); err == nil {
		if len(key) != 32 {
			return nil, fmt.Errorf("%s is not a 32-byte key", path)
		}
		return key, nil
	} else if !errors.Is(err, fs.ErrNotExist) {
		return nil, fmt.Errorf("read %s: %w", path, err)
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return nil, fmt.Errorf("create %s: %w", filepath.Dir(path), err)
	}
	key := secure.RandomBytes(32)
	if err := os.WriteFile(path, key, 0o600); err != nil {
		return nil, fmt.Errorf("write %s: %w", path, err)
	}
	return key, nil
}

// loadOrCreateText is loadOrCreateKey for a secret kept as a line of text.
func loadOrCreateText(path string) ([]byte, error) {
	if raw, err := os.ReadFile(path); err == nil {
		if secret := strings.TrimSpace(string(raw)); len(secret) >= 32 {
			return []byte(secret), nil
		}
		return nil, fmt.Errorf("%s is too short to be a secret", path)
	} else if !errors.Is(err, fs.ErrNotExist) {
		return nil, fmt.Errorf("read %s: %w", path, err)
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return nil, fmt.Errorf("create %s: %w", filepath.Dir(path), err)
	}
	secret := []byte(hex.EncodeToString(secure.RandomBytes(32)))
	if err := os.WriteFile(path, secret, 0o600); err != nil {
		return nil, fmt.Errorf("write %s: %w", path, err)
	}
	return secret, nil
}

// ---------------------------------------------------------------- migrations

//go:embed migrations/*.sql
var migrationFiles embed.FS

// migration is one of the embedded SQL files. Its number is its key in schema_migrations.
type migration struct {
	version int
	name    string
}

func allMigrations() ([]migration, error) {
	entries, err := migrationFiles.ReadDir("migrations")
	if err != nil {
		return nil, err
	}
	sort.Slice(entries, func(i, j int) bool { return entries[i].Name() < entries[j].Name() })
	out := make([]migration, 0, len(entries))
	for _, entry := range entries {
		version, err := strconv.Atoi(strings.SplitN(entry.Name(), "_", 2)[0])
		if err != nil {
			return nil, fmt.Errorf("migration %s: name must start with a number", entry.Name())
		}
		out = append(out, migration{version, entry.Name()})
	}
	return out, nil
}

// migrate applies the SQL files that have not run yet, in order, each in its own
// transaction. A database that is in use is backed up first; the name of that backup is
// returned. An advisory lock keeps two servers from migrating at once.
func (s *Server) migrate(ctx context.Context) (backup string, err error) {
	conn, err := s.db.Acquire(ctx)
	if err != nil {
		return "", err
	}
	defer conn.Release()
	const lockID = 7366826 // arbitrary, fixed
	if _, err := conn.Exec(ctx, "SELECT pg_advisory_lock($1)", lockID); err != nil {
		return "", err
	}
	defer conn.Exec(context.WithoutCancel(ctx), "SELECT pg_advisory_unlock($1)", lockID) //nolint:errcheck
	if _, err := conn.Exec(ctx, `CREATE TABLE IF NOT EXISTS schema_migrations (
		version integer PRIMARY KEY, name text NOT NULL, applied_at timestamptz NOT NULL DEFAULT now())`); err != nil {
		return "", err
	}
	rows, err := conn.Query(ctx, "SELECT version FROM schema_migrations")
	if err != nil {
		return "", err
	}
	done, err := pgx.CollectRows(rows, pgx.RowTo[int])
	if err != nil {
		return "", err
	}
	all, err := allMigrations()
	if err != nil {
		return "", err
	}
	pending := slices.DeleteFunc(all, func(m migration) bool { return slices.Contains(done, m.version) })
	if len(pending) == 0 {
		return "", nil
	}
	if len(done) > 0 {
		if backup, err = s.backupBeforeMigrating(ctx, slices.Max(done)); err != nil {
			return "", err
		}
	}
	for i, m := range pending {
		if err := s.applyMigration(ctx, conn, m); err != nil {
			// Nothing was changed yet, so this backup says nothing new. A server that is
			// started again and again must not fill the disk with them. After a commit without an
			// answer nobody knows: then it stays.
			if i == 0 && backup != "" && !errors.Is(err, errCommitUnclear) {
				os.Remove(filepath.Join(backupDir(s.cfg.DataDir), backup)) //nolint:errcheck
			}
			return "", err
		}
		s.log.Info("applied migration", "name", m.name)
	}
	// Only now: a failed update must not push out the backup from before it.
	if backup != "" {
		if err := removeOldBackups(s.cfg.DataDir, updateBackup, updateBackupsKept); err != nil {
			s.log.Warn("old backups were not removed", "error", err.Error())
		}
	}
	return backup, nil
}

// errCommitUnclear: the commit failed, and the database may have carried it out all the same.
var errCommitUnclear = errors.New("the commit was not confirmed")

func (s *Server) applyMigration(ctx context.Context, conn *pgxpool.Conn, m migration) error {
	sql, err := migrationFiles.ReadFile("migrations/" + m.name)
	if err != nil {
		return err
	}
	tx, err := conn.Begin(ctx)
	if err != nil {
		return err
	}
	defer tx.Rollback(context.WithoutCancel(ctx)) //nolint:errcheck
	if _, err := tx.Exec(ctx, string(sql)); err != nil {
		return fmt.Errorf("migration %s: %w", m.name, err)
	}
	if _, err := tx.Exec(ctx, "INSERT INTO schema_migrations (version, name) VALUES ($1, $2)", m.version, m.name); err != nil {
		return err
	}
	if err := tx.Commit(ctx); err != nil {
		return fmt.Errorf("migration %s: %w: %w", m.name, errCommitUnclear, err)
	}
	return nil
}

// ---------------------------------------------------------------- first start

// bootstrap creates the tenant, a restricted default policy and group, and the owner
// account from REMVANTA_ADMIN_USERNAME and REMVANTA_ADMIN_PASSWORD. Once an owner exists
// those two variables are ignored, so a restart never resets a password.
func (s *Server) bootstrap(ctx context.Context) error {
	return s.tx(ctx, func(tx pgx.Tx) error {
		err := tx.QueryRow(ctx, "SELECT id FROM tenants ORDER BY created_at LIMIT 1").Scan(&s.tenantID)
		if errors.Is(err, pgx.ErrNoRows) {
			s.tenantID = uuid.Must(uuid.NewV7())
			if _, err := tx.Exec(ctx, "INSERT INTO tenants (id, name) VALUES ($1, $2)", s.tenantID, s.cfg.Organization); err != nil {
				return err
			}
			policyID, groupID := uuid.Must(uuid.NewV7()), uuid.Must(uuid.NewV7())
			// The first policy lets the people of a new server use it at once: watch, control and
			// copy text, and reach computers nobody sits at. An app still needs its own switch
			// for that last one, and every such connection needs two-step sign-in.
			if _, err := tx.Exec(ctx, `INSERT INTO policies (id, tenant_id, name, allowed_capabilities, unattended_allowed, max_session_seconds, approval_timeout_seconds)
				VALUES ($1, $2, 'Standard', '{view,control,clipboard,files,browse,audio}', true, 28800, 60)`, policyID, s.tenantID); err != nil {
				return err
			}
			if _, err := tx.Exec(ctx, `INSERT INTO groups (id, tenant_id, name, description, policy_id)
				VALUES ($1, $2, 'Devices', 'Default group', $3)`, groupID, s.tenantID, policyID); err != nil {
				return err
			}
		} else if err != nil {
			return err
		}

		var owners int
		if err := tx.QueryRow(ctx, "SELECT count(*) FROM users WHERE tenant_id=$1", s.tenantID).Scan(&owners); err != nil {
			return err
		}
		if owners > 0 {
			return nil
		}
		switch {
		case s.cfg.AdminUsername == "" || s.cfg.AdminPassword == "":
			s.log.Warn("no owner account exists yet: set REMVANTA_ADMIN_USERNAME and REMVANTA_ADMIN_PASSWORD and restart")
			return nil
		case !usernamePattern.MatchString(s.cfg.AdminUsername):
			return errors.New("REMVANTA_ADMIN_USERNAME must be 2 to 63 lowercase letters, digits, dots, dashes or underscores")
		case len(s.cfg.AdminPassword) < minPasswordLength:
			return fmt.Errorf("REMVANTA_ADMIN_PASSWORD must be at least %d characters", minPasswordLength)
		case s.cfg.AdminPassword == "change-me-to-a-long-password":
			return errors.New("REMVANTA_ADMIN_PASSWORD still has the example value: choose your own")
		}
		id := uuid.Must(uuid.NewV7())
		if _, err := tx.Exec(ctx, `INSERT INTO users (id, tenant_id, username, role, status, password_hash)
			VALUES ($1, $2, $3, 'owner', 'active', $4)`, id, s.tenantID, s.cfg.AdminUsername,
			secure.HashPassword(s.cfg.AdminPassword, s.cfg.PasswordParams)); err != nil {
			return err
		}
		s.log.Info("created the owner account; it must set up two-step sign-in at first sign-in", "username", s.cfg.AdminUsername)
		return s.audit(ctx, tx, auditEntry{Event: "owner.created", Outcome: "success", ActorID: &id, ActorName: s.cfg.AdminUsername})
	})
}

// ---------------------------------------------------------------- database helpers

// querier is what both a transaction and the pool can do.
type querier interface {
	Exec(ctx context.Context, sql string, args ...any) (pgconnCommandTag, error)
	Query(ctx context.Context, sql string, args ...any) (pgx.Rows, error)
	QueryRow(ctx context.Context, sql string, args ...any) pgx.Row
}

// tx runs fn in a transaction and commits it if fn returns nil.
func (s *Server) tx(ctx context.Context, fn func(pgx.Tx) error) error {
	tx, err := s.db.Begin(ctx)
	if err != nil {
		return err
	}
	defer tx.Rollback(context.WithoutCancel(ctx)) //nolint:errcheck
	if err := fn(tx); err != nil {
		return err
	}
	return tx.Commit(ctx)
}

// ---------------------------------------------------------------- rate limiting

// limiter counts failures per key in memory. It protects sign-in and enrollment against
// guessing; a restart clears it, which is acceptable because Argon2 already makes each
// guess expensive.
type limiter struct {
	mu      sync.Mutex
	entries map[string]*limitEntry
	limits  func() (failures int, window time.Duration) // from the security settings
}

type limitEntry struct {
	failures int
	resetAt  time.Time
}

func newLimiter(limits func() (int, time.Duration)) *limiter {
	return &limiter{entries: map[string]*limitEntry{}, limits: limits}
}

// blocked reports whether key has used up its failures, and for how long.
func (l *limiter) blocked(key string, now time.Time) (time.Duration, bool) {
	l.mu.Lock()
	defer l.mu.Unlock()
	e := l.entries[key]
	if e == nil || now.After(e.resetAt) {
		delete(l.entries, key)
		return 0, false
	}
	if failures, _ := l.limits(); e.failures >= failures {
		return e.resetAt.Sub(now), true
	}
	return 0, false
}

func (l *limiter) fail(key string, now time.Time) {
	l.mu.Lock()
	defer l.mu.Unlock()
	e := l.entries[key]
	if e == nil || now.After(e.resetAt) {
		_, window := l.limits()
		e = &limitEntry{resetAt: now.Add(window)}
		l.entries[key] = e
	}
	e.failures++
	if len(l.entries) > 100_000 { // bound memory under a flood of distinct keys
		for k, v := range l.entries {
			if now.After(v.resetAt) {
				delete(l.entries, k)
			}
		}
	}
}

func (l *limiter) reset(key string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	delete(l.entries, key)
}

// clientIP is the address the request came from. A forwarded address is believed only when
// the direct peer is one of the configured trusted proxies.
func (s *Server) clientIP(remoteAddr, forwardedFor string) string {
	host, _, err := net.SplitHostPort(remoteAddr)
	if err != nil {
		host = remoteAddr
	}
	peer, err := netip.ParseAddr(host)
	if err != nil || !s.trusted(peer) {
		return host
	}
	// Walk from the right: the first address that is not one of our proxies is the client.
	parts := strings.Split(forwardedFor, ",")
	for i := len(parts) - 1; i >= 0; i-- {
		addr, err := netip.ParseAddr(strings.TrimSpace(parts[i]))
		if err != nil {
			break
		}
		if !s.trusted(addr) {
			return addr.String()
		}
	}
	return host
}

func (s *Server) trusted(addr netip.Addr) bool {
	addr = addr.Unmap()
	for _, prefix := range s.cfg.TrustedProxies {
		if prefix.Contains(addr) {
			return true
		}
	}
	return false
}
