# Contributing to Remvanta

Thank you for wanting to help. You do not have to write code for that: a clear bug report, or a word that confused you, is just as
useful.

| You want to | Do this |
| --- | --- |
| report a bug | [Open a bug report](https://github.com/Fahed-Alhammadi/Remvanta/issues/new?template=bug_report.yml) |
| suggest something | [Open a suggestion](https://github.com/Fahed-Alhammadi/Remvanta/issues/new?template=feature_request.yml) |
| report a security problem | [Report it privately](https://github.com/Fahed-Alhammadi/Remvanta/security/advisories/new), never in an issue |
| fix a text or a guide | Send a pull request right away |
| change how Remvanta works | Open an issue first, so that we agree on the way before you spend an evening on it |

## Set up

Get the code and build the server image. This needs only Docker:

```bash
git clone https://github.com/Fahed-Alhammadi/Remvanta.git && cd Remvanta
```

```bash
docker build -t remvanta:test .
```

Each part can also be built alone. Start each command below from the project's folder.

### Server

The server needs Go 1.27 and a PostgreSQL 17 database that the tests may wipe:

```bash
cd server && REMVANTA_TEST_DATABASE_URL=postgres://USER:PASSWORD@127.0.0.1:5432/remvanta_test go test ./...
```

### Web console

The console needs Node.js 26 and pnpm. `pnpm build` also copies the result into the server, so a server built
after it contains the console. A server built without it says so on port 8080 and still serves the API.

```bash
cd apps/console && pnpm install && pnpm test && pnpm build
```

For work on the console, start a server on port 8080 and run `pnpm dev`. The end-to-end test needs Docker, a
built image, Go, Node.js with pnpm, and once the browser it drives:

```bash
cd apps/console && pnpm install && pnpm exec playwright install chromium-headless-shell
```

Then:

```bash
REMVANTA_E2E_IMAGE=remvanta:test sh scripts/e2e-console.sh
```

### Core

The core needs Rust and, on a PC with an Intel or AMD processor, [nasm](https://www.nasm.us) on the PATH: without
it the video encoder would be slow, so the build stops. The sound encoder needs [CMake](https://cmake.org) (on a Mac `brew install cmake`) and
on Windows [Ninja](https://ninja-build.org) too, else it is not optimised: Visual Studio's build tools have both, put their folders on the PATH. The build images for Linux have all of them. The core's end-to-end test needs
Docker, a built image, Go, and on macOS the Screen Recording permission for the terminal (or `REMVANTA_E2E_PATTERN=1` to send a drawn picture instead):

```bash
cd core && cargo test
```

```bash
sh scripts/e2e-core.sh remvanta:test
```

### Desktop app

The desktop app is in `apps/desktop`. A debug build is a development copy with its own name
("Remvanta Dev") and its own data folder, and it never registers itself to start with the computer.

On Linux it builds in a container, from any computer with Docker. `check` also runs its tests:

```bash
apps/desktop/build.sh check
```

On a Mac it needs Xcode's command line tools, Rust, Node.js with pnpm and `cargo-about`:

```bash
apps/desktop/build-mac.sh
```

On Windows it needs Rust (MSVC), Node.js with npm, Git for Windows, `cargo-about` and nasm on the PATH, in PowerShell 7. CMake and Ninja are found on the PATH or in Visual Studio.
To make the installer too, add `-Installer`, which also needs NSIS 3:

```
apps\desktop\build.ps1 -Configuration Debug
```

Its end-to-end test runs in containers. It needs the app built with `apps/desktop/build.sh`, the test agent built with
`core/build.sh`, the server image, Go and openssl:

```bash
sh scripts/e2e-desktop.sh remvanta:test
```

The Phase 0 screen-capture test program needs a Mac and Rust.

```bash
cd core/proof && cargo run -- --codec h264
```

Then open `http://127.0.0.1:8477/`. Read [its README](core/proof/README.md) first: it has no sign-in and is for
your own computer only.

## Check your change

Each product has its own workflow, and a pull request starts only those whose files it changes:

| Workflow | What it tests |
| --- | --- |
| [`server.yml`](.github/workflows/server.yml) | the server and its web page |
| [`app.yml`](.github/workflows/app.yml) | the desktop app and the core: on Linux, and on Windows or a Mac only for files of that system |
| [`texts.yml`](.github/workflows/texts.yml) | guides and website. [`pages.yml`](.github/workflows/pages.yml) publishes the website from `main` |
| [`scripts.yml`](.github/workflows/scripts.yml) | shell scripts and the workflows |
| `audit-server.yml`, `audit-apps.yml` | known faults in the libraries, when one changes and every Monday |

They do not wait for each other, and one that fails stops no other. "Ready to merge" ([`ready.yml`](.github/workflows/ready.yml)) looks which ones the change needs and passes
when they passed. Nothing gets into `main` without it, no direct push either. When a job fails for a reason that is not yours, such as no free Mac at GitHub, use "Re-run failed jobs" in that workflow: what passed stays passed, and "Ready to merge" looks again by itself ([`ready-again.yml`](.github/workflows/ready-again.yml)).

Which files belong to what is in [`scripts/parts.sh`](scripts/parts.sh) and in the `paths` of the workflows. A new folder goes into both; `scripts/ci-test.sh` fails when they differ.

The long tests run at night ([`nightly.yml`](.github/workflows/nightly.yml)): the server, the apps on all three systems, each when it changed, and once the two together. Nobody waits for them. So run the one that shows your change yourself. From the project's folder:

| You changed | Run |
| --- | --- |
| the server | `sh scripts/test-server-in-docker.sh` (needs only Docker) |
| the console | `sh scripts/test-console-in-docker.sh` (needs only Docker) |
| the core | `sh scripts/test-core-in-docker.sh` (needs only Docker) |
| the desktop app | `apps/desktop/build.sh check`, then `sh scripts/e2e-desktop.sh remvanta:test` |
| what goes through the server in a session, or the guide for the reverse proxy | `sh scripts/e2e-tunnel.sh remvanta:test` (Linux with Docker) |
| the image or the start scripts | `sh scripts/smoke.sh remvanta:test` |
| a text or a guide | `python3 scripts/check-links.py` |

The other end-to-end tests are the `scripts/e2e-*.sh` files. Each says at its top what it needs and what it shows. They start
containers of their own and remove them afterwards. The pictures of the README are made by `scripts/readme-pictures.mjs`.

## Make a release

For those who may write to the repository. The server and the apps are released apart, each with a number of its own
([ADR 0025](docs/adr/0025-server-and-apps-apart.md)). The tag builds and checks, and a second step publishes. In between nothing changes for anybody. The files are
not secret, though: the repository is public, so any signed-in user of GitHub can download the artifacts of a run, for 7 days also when a check failed.

| | The server | The apps |
| --- | --- | --- |
| Version | only the tag | `core/Cargo.toml` and `apps/desktop/src-tauri/Cargo.toml` with their lock files |
| In the changelog | `## Server 0.17.0 (date)` | `## App 0.17.0 (date)` |
| Full test | `gh workflow run nightly.yml --ref main -f part=server` | `gh workflow run nightly.yml --ref main -f part=apps` |
| Tag | `server-v0.17.0` | `v0.17.0` |
| Made by | [`release-server.yml`](.github/workflows/release-server.yml) | [`release-apps.yml`](.github/workflows/release-apps.yml) |
| Ends in | the image without a name, and a draft | the files of the apps in a draft |
| Publish | `gh workflow run publish.yml -f tag=server-v0.17.0` | `gh workflow run publish.yml -f tag=v0.17.0` |

When a change needs both, release the server first: an older app goes on working with it.

1. Move "Unreleased server" or "Unreleased app" in the changelog under the new version, for the apps also set the version. README.md, `Website/` and the bug report form go
   on naming the published version: the website is public as soon as it is pushed.
2. When that is on `main`, start the full test and wait until it is green. When a night has tested exactly this commit already, that counts. To release both from one commit, use `-f part=all`. The next step refuses without it, and looks only at the part that is released: a fault in the apps does not hold back the server. Also run
   `gh workflow run codeql.yml` and look at what it finds under "Security".
3. Push the tag, alone. Everything is built once and used on clean computers: the image starts new and on data of the published version before; each app is installed and
   opened, also over the version before, and on Linux and on the Mac added to a server. The run's summary shows the digest of the image or the SHA-256 of each file.
4. Do by hand what those computers cannot, with exactly the image or the files of the draft (`gh release download v0.17.0`).
   - **Apps, on Windows, always:** the runner reaches no server. Take a test PC without Remvanta and put the new `Setup.exe` into
     `apps\desktop\build` there, as the only one with that kind of name. Run
     [`scripts/e2e-windows-service.sh`](scripts/e2e-windows-service.sh) twice with `REMVANTA_E2E_RELEASE=1` and the published server image (its top
     says what else it needs): once as it is, which adds the PC and uses it from far, and once with `REMVANTA_E2E_OLD` naming the published
     `Setup.exe` before, which adds that one, runs the new one over it and reaches the same computer again. It prints the SHA-256 of the new one.
   - **What this version changed:** try it on every system it ships to.
   - **Apps, on a Mac:** no check starts a session with these files, because that needs a person's yes to Screen Recording. Try it on a Mac that is
     free for tests, or say so in [docs/tested.md](docs/tested.md).
5. Publish. This builds nothing: it refuses unless the whole run passed and what it publishes is what was checked. It cannot know
   whether step 4 was done. If it stops half way, start it again. From here on **never use "Re-run all jobs" on the run of the
   tag**: GitHub then removes what that run has kept, and `publish.yml` cannot compare any more. If it happened, go on with the next
   version number.
6. Now name the new version in README.md (the status line), in `Website/index.html` (twice) and in the
   placeholder of `.github/ISSUE_TEMPLATE/bug_report.yml`, as a commit of only texts. What the website says about anything new in this
   version comes in this commit too, not before.

A release of the server is never marked "latest" on GitHub: that place belongs to the apps, because every installed app looks for a new version there.

**A check failed?** When the runner was at fault, run the failed jobs again. Otherwise nothing gets published. Delete the draft
(`gh release delete v0.17.0`), and for the server on the [package's page](https://github.com/Fahed-Alhammadi/Remvanta/pkgs/container/remvanta) the image: the
untagged version with the digest in the run's summary, and what belongs to it (its signature is listed as `sha256-` and that digest). Then fix
the fault and use the next version number. A tag is never moved.

**You changed the checks of the apps?** They can be tried without a release, with a version that is out:

```bash
gh workflow run release-check.yml -f tag=v0.16.0
```

`scripts/release-test.sh` tests the refusals. It needs only bash and jq.

## What a good pull request looks like

- **One thing at a time.** Two small pull requests are easier than one big one.
- **A test that fails without your change**, if the project has tests for that part.
- **Say how you tried it**, not only that the tests pass.
- **A line in [CHANGELOG.md](CHANGELOG.md)** under "Unreleased server" or "Unreleased app" when users notice the change.
- **No secrets**, real addresses or names of real people in code, tests or pictures.

## How Remvanta is made

- **The host decides.** A computer checks every grant itself: who signed it, what a person there said yes to, its own switch,
  and the keys it knows. The server is not trusted to decide alone. One thing the computer does take from it, signed: who
  is asking, and with nobody there also that this person may use the computer
  ([ADR 0013](docs/adr/0013-unattended-trusts-the-server.md)).
- **One core.** Sessions, keys, capture and input live in one Rust core. The app, the services and the test agent all use it.
- **The contract comes first.** [`contracts/openapi.yaml`](contracts/openapi.yaml) describes the API and the signaling messages,
  and the server's tests check each answer against it.
- **Tests act like people.** The end-to-end tests read what a window shows and move a real pointer, mostly on virtual screens.
- **Decisions are written down** in [`docs/adr/`](docs/adr/README.md), with the reason. Remvanta is at an early stage, so its
  interfaces still change.

## Where things are

| Part | Technology |
|---|---|
| Server | Go, PostgreSQL 17, coturn |
| Web console | React, TypeScript, Vite. No interface framework; the console is compiled into the server |
| Shared core | Rust, libwebrtc |
| Desktop app | One app for Mac, Windows and Linux: Tauri 2 (Rust) around the core, pages in React and TypeScript drawn by the system's web view. It only shares the computer it runs on. Tauri's updater. A small Swift part on a Mac (Secure Enclave, login item) |

```
apps/        console (the web console); desktop (the app for Mac, Windows and Linux)
contracts/   openapi.yaml (API and signaling messages), control.md (messages between the browser and
             the computer in a session) and vectors/ (test vectors)
core/        Rust core: crates/protocol, crates/engine, agent (a command-line device for tests);
             core/proof is the Phase 0 test program
server/      Go server: cmd/remvanta, internal/api, internal/secure, internal/console (the built console)
docker/      entrypoint and start script of the image
scripts/     link check, README pictures, the image smoke test, and the end-to-end tests (console, core, browser, port 443 alone, desktop app)
docs/guides/ guides for people who use Remvanta
docs/adr/    recorded decisions
docs/security/  security designs
docs/versions.md  dependency versions in use
Website/     the project website
```

How the app and the core talk is in [docs/core-interface.md](docs/core-interface.md), and how two devices verify each other in
[docs/security/peer-binding.md](docs/security/peer-binding.md).

## License

What you contribute is released under the [MIT License](LICENSE), like the rest of Remvanta.
