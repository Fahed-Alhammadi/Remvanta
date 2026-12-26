// Command remvanta is the Remvanta server.
//
//	remvanta serve        run the server
//	remvanta healthcheck  exit 0 if a running server answers on its own port
//	remvanta relay-credentials  print a one-minute relay user name and password
//	remvanta backup [-]   write a backup into the data folder, or to standard output with "-"
//	remvanta restore <file|->  check a backup and stage it; it is applied at the next start
//	remvanta restore-apply  used by the start script: apply a staged restore
//	remvanta reset-owner [username]  print a link that lets an owner set a new password
//	remvanta version
package main

import (
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/signal"
	"strings"
	"syscall"
	"time"

	"github.com/Fahed-Alhammadi/Remvanta/server/internal/api"
)

func main() {
	command := "serve"
	if len(os.Args) > 1 {
		command = os.Args[1]
	}
	switch command {
	case "serve":
		if err := serve(); err != nil {
			fmt.Fprintln(os.Stderr, "remvanta:", err)
			os.Exit(1)
		}
	case "healthcheck":
		os.Exit(healthcheck())
	case "relay-credentials":
		// Prints a relay user name and password that are valid for one minute. Used by the
		// image's smoke test and for checking a relay by hand.
		dir := os.Getenv("REMVANTA_DATA_DIR")
		if dir == "" {
			dir = "/data"
		}
		secret, err := os.ReadFile(dir + "/secrets/turn.secret")
		if err != nil {
			fmt.Fprintln(os.Stderr, "remvanta:", err)
			os.Exit(1)
		}
		user, password := api.RelayCredentials([]byte(strings.TrimSpace(string(secret))), time.Minute)
		fmt.Println(user)
		fmt.Println(password)
	case "backup", "restore", "restore-apply":
		if err := backupCommand(command, os.Args[2:]); err != nil {
			fmt.Fprintln(os.Stderr, "remvanta:", err)
			os.Exit(1)
		}
	case "reset-owner":
		if err := resetOwnerCommand(os.Args[2:]); err != nil {
			fmt.Fprintln(os.Stderr, "remvanta:", err)
			os.Exit(1)
		}
	case "version":
		fmt.Println(api.Version)
	default:
		fmt.Fprintln(os.Stderr, "usage: remvanta serve | healthcheck | relay-credentials | backup [-] | restore <file|-> | reset-owner [username] | version")
		os.Exit(64)
	}
}

// asDataOwner makes a command started as root (docker exec's default) continue as the user
// that owns the data folder, which is the user the server runs as. Root in the container
// has no right to read that folder, and files it wrote there would be unreadable to the
// server.
func asDataOwner(dir string) error {
	if os.Geteuid() != 0 {
		return nil
	}
	info, err := os.Stat(dir)
	if err != nil {
		return err
	}
	owner, ok := info.Sys().(*syscall.Stat_t)
	if !ok || owner.Uid == 0 {
		return nil
	}
	if err := syscall.Setgroups([]int{int(owner.Gid)}); err != nil {
		return fmt.Errorf("cannot switch to the data folder's user: %w", err)
	}
	if err := syscall.Setgid(int(owner.Gid)); err != nil {
		return fmt.Errorf("cannot switch to the data folder's user: %w", err)
	}
	if err := syscall.Setuid(int(owner.Uid)); err != nil {
		return fmt.Errorf("cannot switch to the data folder's user: %w", err)
	}
	return nil
}

// dataAccess gives a command the data folder and the database's address, as the user the
// server runs as.
func dataAccess() (dir, dbURL string, err error) {
	if dir = os.Getenv("REMVANTA_DATA_DIR"); dir == "" {
		dir = "/data"
	}
	if dbURL = os.Getenv("REMVANTA_DATABASE_URL"); dbURL == "" {
		return "", "", errors.New("REMVANTA_DATABASE_URL is not set")
	}
	return dir, dbURL, asDataOwner(dir)
}

// resetOwnerCommand prints a link. It changes nothing about the owner: the running server does
// that when the link is used.
func resetOwnerCommand(args []string) error {
	if len(args) > 1 {
		return errors.New("usage: remvanta reset-owner [username]")
	}
	_, dbURL, err := dataAccess()
	if err != nil {
		return err
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	defer stop()
	token, owner, _, err := api.OwnerResetLink(ctx, dbURL, strings.Join(args, ""), time.Now())
	if err != nil {
		return err
	}
	address := strings.TrimRight(os.Getenv("REMVANTA_PUBLIC_URL"), "/")
	fmt.Println("Open this link within 15 minutes. It works once.")
	if address == "" {
		fmt.Println("Put your server's address in front of it.")
	}
	fmt.Printf("\n%s/reset#%s\n\n", address, token)
	fmt.Printf("Using it ends every sign-in of %s and removes their passkeys, authenticator and recovery codes. Until then nothing changes.\n", owner)
	return nil
}

func backupCommand(command string, args []string) error {
	dir, dbURL, err := dataAccess()
	if err != nil {
		return err
	}
	syscall.Umask(0o077)
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	defer stop()
	switch command {
	case "backup":
		if len(args) > 1 || len(args) == 1 && args[0] != "-" {
			return errors.New(`usage: remvanta backup [-]`)
		}
		// What the database has, not what this program knows: before an update has finished, the
		// older version must still take the file back.
		schema, err := api.DatabaseSchema(ctx, dbURL)
		if err != nil {
			return err
		}
		if len(args) == 1 {
			return api.WriteBackup(ctx, dbURL, dir, schema, time.Now(), os.Stdout)
		}
		name, err := api.SaveBackup(ctx, dbURL, dir, "manual", schema, time.Now())
		if err != nil {
			return err
		}
		fmt.Println("backups/" + name)
		return nil
	case "restore":
		if len(args) != 1 {
			return errors.New(`usage: remvanta restore <file|->`)
		}
		var in io.Reader = os.Stdin
		if args[0] != "-" {
			file, err := os.Open(args[0])
			if err != nil {
				return err
			}
			defer file.Close()
			in = file
		}
		manifest, err := api.StageRestore(in, dir)
		if err != nil {
			return err
		}
		fmt.Printf("The backup of %s (Remvanta %s) is ready. Restart the container to apply it.\n", manifest.CreatedAt.Format("2006-01-02 15:04 MST"), manifest.Version)
		fmt.Println("Everything now on this server will be replaced by the backup.")
		return nil
	}
	if !api.RestorePending(dir) && !api.RestoreUnfinished(dir) {
		return nil
	}
	fmt.Println("remvanta: applying the staged restore")
	if err := api.ApplyRestore(ctx, dbURL, dir); err != nil {
		if api.RestoreUnfinished(dir) {
			return fmt.Errorf("the restore stopped while it replaced the data and will be finished at the next start: %w", err)
		}
		return fmt.Errorf("the restore was not applied and the existing data is in place: %w", err)
	}
	fmt.Println("remvanta: the restored data is in place; the server confirms it when it has started")
	return nil
}

func serve() error {
	log := slog.New(slog.NewJSONHandler(os.Stdout, nil))
	cfg, err := api.ConfigFromEnv()
	if err != nil {
		return err
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	defer stop()

	// Long, because a new version first makes a backup and then changes the database, and both
	// take their time when it is large.
	startCtx, cancel := context.WithTimeout(ctx, time.Hour)
	server, err := api.New(startCtx, cfg, log)
	cancel()
	if err != nil {
		return err
	}
	defer server.Close()

	httpServer := &http.Server{
		Addr:              cfg.Listen,
		Handler:           server.Handler(),
		ReadHeaderTimeout: 10 * time.Second,
		ReadTimeout:       30 * time.Second,
		WriteTimeout:      60 * time.Second,
		IdleTimeout:       120 * time.Second,
		MaxHeaderBytes:    32 * 1024,
	}
	go server.Run(ctx)
	failed := make(chan error, 1)
	go func() { failed <- httpServer.ListenAndServe() }()
	log.Info("remvanta is listening", "address", cfg.Listen, "version", api.Version)

	select {
	case err := <-failed:
		return err
	case <-ctx.Done():
	}
	log.Info("shutting down")
	shutdownCtx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := httpServer.Shutdown(shutdownCtx); err != nil && !errors.Is(err, http.ErrServerClosed) {
		return err
	}
	return nil
}

// healthcheck is what the image's HEALTHCHECK runs, so the image needs no curl.
func healthcheck() int {
	listen := os.Getenv("REMVANTA_LISTEN")
	if listen == "" {
		listen = ":8080"
	}
	_, port, err := net.SplitHostPort(listen)
	if err != nil {
		return 1
	}
	client := &http.Client{Timeout: 3 * time.Second}
	resp, err := client.Get("http://127.0.0.1:" + port + "/readyz")
	if err != nil {
		return 1
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return 1
	}
	return 0
}
