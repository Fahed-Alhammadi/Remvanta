// Command remvanta-e2edb creates or drops the database the console's end-to-end test uses.
// It exists so the test needs no psql on the machine that runs it.
//
//	remvanta-e2edb create|drop postgres://user:pass@host:port name
package main

import (
	"context"
	"fmt"
	"os"
	"regexp"
	"time"

	"github.com/jackc/pgx/v5"
)

func main() {
	if len(os.Args) != 4 || (os.Args[1] != "create" && os.Args[1] != "drop") {
		fmt.Fprintln(os.Stderr, "usage: remvanta-e2edb create|drop <server url> <database name>")
		os.Exit(64)
	}
	name := os.Args[3]
	// The name goes into the statement as an identifier, so only a plain name is accepted.
	if !regexp.MustCompile(`^[a-z][a-z0-9_]{0,40}$`).MatchString(name) || name == "postgres" {
		fmt.Fprintln(os.Stderr, "remvanta-e2edb: not a database name this tool will touch:", name)
		os.Exit(64)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	conn, err := pgx.Connect(ctx, os.Args[2]+"/postgres")
	if err != nil {
		fmt.Fprintln(os.Stderr, "remvanta-e2edb:", err)
		os.Exit(1)
	}
	defer conn.Close(ctx) //nolint:errcheck
	statements := []string{"DROP DATABASE IF EXISTS " + name + " WITH (FORCE)"}
	if os.Args[1] == "create" {
		statements = append(statements, "CREATE DATABASE "+name)
	}
	for _, sql := range statements {
		if _, err := conn.Exec(ctx, sql); err != nil {
			fmt.Fprintln(os.Stderr, "remvanta-e2edb:", err)
			os.Exit(1)
		}
	}
}
