// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import type { Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "./api";
import { Session } from "./session";
import type { SessionContext } from "./session";
import { StepUp } from "./stepup";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const stale = [403, { error: { code: "STEP_UP_REQUIRED", message: "Confirm it is you first.", request_id: "r" } }] as const;
const noPasskey = [409, { error: { code: "NO_PASSKEY", message: "You have no passkey yet.", request_id: "r" } }] as const;
const start = (n: number) => [200, { ceremony_id: `c${n}`, options: { challenge: "AAAA", allowCredentials: [{ id: "AQID", type: "public-key" }], userVerification: "required" } }] as const;
const bytes = new Uint8Array([1, 2, 3]).buffer;
const credential = { id: "AQID", rawId: bytes, type: "public-key", getClientExtensionResults: () => ({}), response: { clientDataJSON: bytes, authenticatorData: bytes, signature: bytes, userHandle: null } };

let root: Root;
let host: HTMLElement;
let asked: { path: string; body: unknown }[];
let answers: Record<string, (readonly [number, unknown])[]>;
const touchKey = vi.fn();

/** A page over https or not, whose server gives these answers in turn. The last one stays. */
async function open(secure: boolean, given: typeof answers) {
  answers = given;
  vi.stubGlobal("isSecureContext", secure);
  await act(async () => root.render(<Session.Provider value={{ user: { mfa_enabled: true } } as SessionContext}><StepUp /></Session.Provider>));
}
const tick = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });
const button = (name: string) => [...host.querySelectorAll("button")].find((b) => b.textContent === name || b.getAttribute("aria-label") === name);
const click = async (name: string) => { await act(async () => button(name)!.click()); await tick(); };
const sent = (path: string) => asked.filter((a) => a.path === path);
const OPTIONS = "/auth/step-up/passkey/options";
const CHANGE = "/devices/1";

beforeEach(() => {
  asked = [];
  touchKey.mockReset();
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  vi.stubGlobal("PublicKeyCredential", function () {});
  Object.defineProperty(navigator, "credentials", { configurable: true, value: { get: touchKey } });
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    const path = url.replace("/api/v1", "");
    asked.push({ path, body: init.body ? JSON.parse(init.body as string) : undefined });
    const list = answers[path]!;
    const [status, body] = list.length > 1 ? list.shift()! : list[0]!;
    return new Response(status === 204 ? null : JSON.stringify(body), { status });
  });
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
});

describe("confirming who it is", () => {
  it("takes a passkey with one press, then sends the change again", async () => {
    await open(true, { [CHANGE]: [stale, [204, null]], [OPTIONS]: [start(1)], "/auth/step-up/passkey": [[200, { verified_until: "" }]] });
    touchKey.mockResolvedValue(credential);
    let done = false;
    await act(async () => { void api.delete(CHANGE).then(() => { done = true; }); });
    await tick();
    expect(document.activeElement).toBe(button("Use a passkey"));
    // Asked for nothing until the press, and by then the options are here.
    expect(touchKey).not.toHaveBeenCalled();
    const before = asked.length;
    act(() => button("Use a passkey")!.click());
    expect(touchKey).toHaveBeenCalledTimes(1);
    expect(asked.length).toBe(before);
    await tick();
    expect(sent("/auth/step-up/passkey")[0]!.body).toMatchObject({ ceremony_id: "c1", credential: { id: "AQID" } });
    expect(done).toBe(true);
    expect(host.querySelector("dialog")).toBeNull();
  });

  it("still takes a code below the passkey", async () => {
    await open(true, { [CHANGE]: [stale], [OPTIONS]: [start(1)] });
    await act(async () => { void api.delete(CHANGE).catch(() => {}); });
    await tick();
    expect(host.textContent).toContain("Or enter a code from your authenticator app");
    expect(host.querySelector("input.code")).not.toBeNull();
    expect(button("Use a recovery code")).toBeDefined();
  });

  it("says when no passkey was used, and starts anew for the next try", async () => {
    await open(true, { [CHANGE]: [stale], [OPTIONS]: [start(1), start(2)], "/auth/step-up/passkey": [[200, { verified_until: "" }]] });
    await act(async () => { void api.delete(CHANGE).catch(() => {}); });
    await tick();
    touchKey.mockRejectedValueOnce(new DOMException("no", "NotAllowedError"));
    await click("Use a passkey");
    expect(host.querySelector("[role=alert]")!.textContent).toContain("No passkey was used");
    touchKey.mockResolvedValue(credential);
    await click("Use a passkey");
    expect(sent("/auth/step-up/passkey").map((a) => (a.body as { ceremony_id: string }).ceremony_id)).toEqual(["c2"]);
  });

  it("asks for a code alone when the person has no passkey", async () => {
    await open(true, { [CHANGE]: [stale], [OPTIONS]: [noPasskey] });
    await act(async () => { void api.delete(CHANGE).catch(() => {}); });
    await tick();
    expect(host.querySelector("dialog")).not.toBeNull();
    expect(button("Use a passkey")).toBeUndefined();
    expect(document.activeElement).toBe(host.querySelector("input.code"));
  });

  it("does not ask the server for one where the browser has none, as over plain http", async () => {
    await open(false, { [CHANGE]: [stale], [OPTIONS]: [start(1)] });
    await act(async () => { void api.delete(CHANGE).catch(() => {}); });
    await tick();
    expect(sent(OPTIONS)).toEqual([]);
    expect(button("Use a passkey")).toBeUndefined();
    expect(host.querySelector("input.code")).not.toBeNull();
  });

  it("cannot open itself again from the inside", async () => {
    await open(true, { [CHANGE]: [stale], [OPTIONS]: [stale] });
    let failed = false;
    await act(async () => { void api.delete(CHANGE).catch(() => { failed = true; }); });
    await tick();
    expect(sent(OPTIONS)).toHaveLength(1);
    await click("Cancel");
    expect(failed).toBe(true);
  });
});
