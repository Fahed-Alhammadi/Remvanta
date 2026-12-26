# Readiness list Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The web page says for each computer whether it can be reached with nobody there, and what is missing.

**Architecture:** Everything needed is in what the server already sends about a computer, its group and its policy, so the rules are one pure function in the console. No new
route, no migration. One repair in the core: a computer that takes no connections no longer says that it takes them with nobody there.

**Tech Stack:** TypeScript, React (console), Rust (core). No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-26-one-server-one-page-design.md`, part 2, "Before anything else".

## Global Constraints

- It takes nothing away and changes nothing by itself. It must work with apps from 0.7 on, which report nothing new.
- A computer is "Ready" only when nothing known stands in the way. What cannot be known is said, not guessed.
- Simple words, no em dashes, strict content policy (no inline style).

## Review Focus

- The switch "Allow requests to connect" is off: not ready. Apps up to 0.10.0 do not tell; the page says so (core test).
- A server build with no release number: no computer is called old (unit test).
- A Linux computer with Wayland: named as the reason, not "permission" (unit test).
- The app's own entry on a PC with the service: not listed (unit test).
- The policies cannot be loaded: no "Ready" is shown for what was not checked (unit test).

### Task 1: The rules
**Files:** Create `apps/console/src/readiness.ts`, `apps/console/src/readiness.test.ts`
**Produces:** `missing(d: Device, server: { version: string; policy?: Policy }): Missing[]` with `Missing = { code: string; title: string; fix: string; on: "computer" | "server" }`;
`remarks(d: Device): string[]`; `listed(devices: Device[]): Device[]`
- [x] Failing tests for every reason, the order, and the lines of Review Focus; run `pnpm test`
- [x] Implement; run again; commit

### Task 2: The page
**Files:** Create `apps/console/src/pages/readiness.tsx`; modify `app.tsx` (route `/readiness`, owners and admins), `pages/devices.tsx` (a line that leads there), `pages/device.tsx`
(what is missing on this computer), `app.css`
**Consumes:** Task 1. **Produces:** `useReadiness()`, `Readiness`, `MissingList`
- [x] Browser test in `e2e/console.spec.ts`: Admin MacBook is ready; Mac mini lacks nothing but the policy; Ubuntu Lab names the screen
- [x] Implement; type check; commit

### Task 3: The core tells the truth
**Files:** `core/crates/engine/src/runtime.rs`
**Produces:** `tells_unattended(on: bool, hosting: bool, trial: bool) -> bool`, used for the value in the heartbeat. A trial tells what the installed version tells.
- [x] Failing test; implement; run the core tests on Linux; commit

### Task 4: Words
**Files:** `CHANGELOG.md`, `docs/features.md`, `docs/tested.md`
- [x] Say what the list can and cannot see; `python3 scripts/check-links.py`; commit
