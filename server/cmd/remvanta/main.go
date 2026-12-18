// Command remvanta is the Remvanta server.
//
//	remvanta serve        run the server
//	remvanta healthcheck  exit 0 if a running server answers on its own port
//	remvanta relay-credentials  print a one-minute relay user name and password
//	remvanta version
package main

import (
	"context"
	"errors"
	"fmt"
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
	case "version":
		fmt.Println(api.Version)
	default:
		fmt.Fprintln(os.Stderr, "usage: remvanta serve | healthcheck | relay-credentials | version")
		os.Exit(64)
	}
}

func serve() error {
	log := slog.New(slog.NewJSONHandler(os.Stdout, nil))
	cfg, err := api.ConfigFromEnv()
	if err != nil {
		return err
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	defer stop()

	startCtx, cancel := context.WithTimeout(ctx, 60*time.Second)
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
