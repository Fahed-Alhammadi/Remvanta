// Package console holds the built web console, so the server is one file to run.
//
// The files are put in web/ by "pnpm build" in apps/console. Without them the server still
// builds and runs; it then says the console is not part of the build.
package console

import (
	"embed"
	"io/fs"
)

//go:embed all:web
var embedded embed.FS

// Files is the console's files, with index.html at the root if the console was built.
func Files() fs.FS {
	sub, err := fs.Sub(embedded, "web")
	if err != nil {
		panic(err) // the directory is embedded above, so this cannot happen
	}
	return sub
}
