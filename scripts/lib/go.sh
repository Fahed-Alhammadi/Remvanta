# shellcheck shell=sh
# Builds one of the server's Go programs for a test. Source it, then:
#
#   gobuild OUT PACKAGE [GOOS GOARCH]     e.g. gobuild "$WORK/testowner" ./cmd/remvanta-testowner
#
# With Go on this computer it is a plain `go build`. Without it (a Mac kept free of Go), it
# builds on the computer named in REMVANTA_GO_HOST (an ssh name; Go must be on its PATH or in
# ~/tools/go/bin) for this computer's system and processor, and copies the program back.
# The copy of server/ it builds from lives in REMVANTA_GO_DIR there (default
# Remvanta/_vm/gobuild) and is kept between runs, so the second build is quick.
# Needs ROOT (the project folder) to be set.

gobuild() {
    gb_out=$1
    gb_pkg=$2
    gb_os=${3:-$(uname -s | tr '[:upper:]' '[:lower:]')}
    gb_arch=${4:-$(uname -m | sed 's/x86_64/amd64/; s/aarch64/arm64/')}
    if command -v go >/dev/null 2>&1; then
        (cd "$ROOT/server" && GOOS="$gb_os" GOARCH="$gb_arch" go build -o "$gb_out" "$gb_pkg")
        return
    fi
    if [ -z "${REMVANTA_GO_HOST:-}" ]; then
        echo "Go is not installed here. Install it, or set REMVANTA_GO_HOST to an ssh name of a computer that has it." >&2
        return 1
    fi
    gb_dir=${REMVANTA_GO_DIR:-Remvanta/_vm/gobuild}
    gb_name=$(basename "$gb_out")-$gb_os-$gb_arch
    # shellcheck disable=SC2029  # the folder and names are meant to be expanded here
    ssh -o BatchMode=yes "$REMVANTA_GO_HOST" "mkdir -p '$gb_dir/server' '$gb_dir/out'" &&
        rsync -a --delete "$ROOT/server/" "$REMVANTA_GO_HOST:$gb_dir/server/" &&
        ssh -o BatchMode=yes "$REMVANTA_GO_HOST" "PATH=\$HOME/tools/go/bin:\$PATH; cd '$gb_dir/server' && GOOS=$gb_os GOARCH=$gb_arch CGO_ENABLED=0 go build -o '../out/$gb_name' '$gb_pkg'" &&
        rsync -a "$REMVANTA_GO_HOST:$gb_dir/out/$gb_name" "$gb_out" && chmod +x "$gb_out"
}
