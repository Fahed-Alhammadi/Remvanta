# Files and sound in the browser Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From the web page: browse the disk of a computer, fetch files, send files to a chosen folder, and hear its sound.

**Architecture:** The `files` data channel of today gets three messages (`list`, `listing`, `fetch`) and two fields. They count only with the new right `browse`, so an older computer, server or rule never
gives the whole disk by accident. Every touch of the disk happens on a thread of its own that first becomes the signed-in person. Sound is the track the host already sends.

**Tech Stack:** Rust (core, service), TypeScript. New in the console: `@noble/hashes` (SHA-256 in pieces, which WebCrypto cannot do).

**Spec:** `docs/superpowers/specs/2026-12-26-one-server-one-page-design.md`, part 2a

## Global Constraints

- Only what the signed-in person may open. At the lock and sign-in screens there are no files. Names never go to the server.
- No deleting, renaming or replacing. 1 GiB a file, 5 GiB a session, two at once in each direction.
- `browse` needs: the policy, the person's place in the group, the computer's own switch, and a fresh second step when the session starts.
- An app with `browse` works with a 0.10 server (which refuses a heartbeat with a word it does not know), and a new server with older apps.
- Paths are absolute; no network paths (`\\server\share` would hand out the person's Windows sign-in), no device paths.

## Review Focus

- A link from the person's folder to a file only root or the system may read: refused (service test).
- A pipe, a device or a folder instead of a file: refused, and nothing hangs (unit test).
- The session ends while a file is being made in a chosen folder: no part file stays (unit test).
- A stick without hard links: a sent file is saved all the same and replaces nothing (unit test for the fallback).
- 100,000 files in a folder: the page says that it shows only a part (unit test).

### Task 1: The core reads and writes as the person
**Files:** Create `core/crates/engine/src/disk.rs`; modify `files.rs`, `runtime.rs`, `lib.rs`, `contracts/control.md`
### Task 2: The service becomes the person
**Files:** `apps/desktop/src-tauri/src/service/{linux,win,host}.rs`, `service.rs`
### Task 3: The right and the switch
**Files:** `server/internal/api/{groups,sessions,server}.go`, `contracts/openapi.yaml`, console policies and readiness, the app's This computer page
### Task 4: The page
**Files:** Create `apps/console/src/viewer/{files,sha256}.ts`, `pages/files.tsx`; modify `viewer/session.ts`, `pages/control.tsx`
### Task 5: Tests on Linux, Windows and in a real browser; words; security review
