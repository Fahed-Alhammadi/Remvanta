// The reverse proxy reads its configuration again while a session runs. Run by scripts/e2e-tunnel.sh, with 150 ms
// each way between the browser and the proxy, and 50 between the proxy and the computers. Caddy closes every WebSocket then, with the word that a browser gives when a
// tab is closed; nginx leaves them open. And a page that is loaded again while a person at the computer is asked.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { canvas, closeAll, direct, line, moving, nap, open, problems, reread, route, session, signedIn, tell, through, wishes } from "./through";

/** The server ends what a page does not go on with 10 s after such a word, and looks once a second. */
const OVER = 13_000;
const caddy = process.env.REMVANTA_E2E_BEHIND === "caddy";

test.describe.configure({ mode: "serial" });
let page: Page;
test.beforeAll(async ({ browser }) => { await line(0, 100); page = await signedIn(browser); });
test.afterEach(async ({}, info) => {
  if (info.status !== info.expectedStatus) await tell(page.context());
  await closeAll(page);
});
test.afterAll(async () => { await line(); });

/** New pictures a second that WebRTC brought, by the block that moves in the drawn picture. */
const frames = (p: Page) => p.locator("video").evaluate(async (v: HTMLVideoElement) => {
  const row = new OffscreenCanvas(600, 1).getContext("2d", { willReadFrequently: true })!;
  let [before, n] = ["", 0];
  for (const end = performance.now() + 3000; performance.now() < end; await new Promise((r) => requestAnimationFrame(r))) {
    row.drawImage(v, 110, 476, 600, 1, 0, 0, 600, 1);
    const now = row.getImageData(0, 0, 600, 1).data.join();
    if (now !== before) n++;
    before = now;
  }
  return Math.round(n / 3);
});

for (const always of [true, false]) {
  test(`the proxy's configuration is read again during a session ${always ? "through the server alone" : "over WebRTC"}`, async () => {
    await wishes(page, "Den PC", { always });
    let [closed, back] = [0, 0];
    page.context().once("page", (p) => p.on("websocket", (ws) => {
      if (!ws.url().includes("/ws/v1?")) return;
      ws.on("close", () => { closed ||= Date.now(); });
      ws.on("framereceived", (f) => { if (closed && String(f.payload).includes('"lease.renewed"')) back ||= Date.now(); });
    }));
    const p = await open(page, "Den PC");
    await expect(always ? through(p) : direct(p)).toBeVisible({ timeout: 40_000 });
    const way = always ? "CONNECTED|server|server" : "CONNECTED|direct|direct";
    await expect.poll(route).toBe(way);
    const pictures = () => (always ? moving(p, 3) : frames(p));
    await nap(2000);
    const before = await pictures();
    expect(before).toBeGreaterThan(2);
    const id = session();
    const began = Date.now();
    await reread();
    if (caddy) {
      // Else this proves nothing.
      await expect.poll(() => closed, "Caddy closed the page's connection").toBeGreaterThan(0);
      await expect.poll(() => back, "the page goes on with its session").toBeGreaterThan(0);
      console.log(`the page's connection was closed, and it went on with its session after ${back - closed} ms`);
    }
    await nap(began + OVER - Date.now());
    if (!caddy) expect(closed, "nginx leaves the connection open").toBe(0);
    expect(session(), "it goes on in the same session").toBe(id);
    await expect.poll(route).toBe(way);
    await expect(always ? through(p) : direct(p)).toBeVisible();
    const after = await pictures();
    console.log(`pictures a second: ${before} before, ${after} after`);
    expect(after).toBeGreaterThan(before / 2);
    if (always) await expect(canvas(p)).toBeVisible();
    await expect(p.getByText("Reconnecting")).toHaveCount(0);
    expect(problems).toEqual([]);
  });
}

test("a page that is loaded again while a person is asked keeps its new request", async () => {
  await wishes(page, "Desk PC", {});
  const waiting = (p: Page) => p.getByText(/^Waiting for/);
  const p = await open(page, "Desk PC", waiting);
  await expect.poll(route).toBe("AWAITING_APPROVAL||");
  const before = session();
  await p.reload();
  await expect.poll(session, { timeout: 30_000 }).not.toBe(before);
  const id = session();
  await nap(OVER);
  expect(session()).toBe(id);
  expect(route()).toBe("AWAITING_APPROVAL||");
  await expect(waiting(p).first()).toBeVisible();
});

test("a page that is loaded again connects at once, also when nothing of what the old one said has arrived", async () => {
  await wishes(page, "Den PC", { always: true });
  const p = await open(page, "Den PC");
  await expect(through(p)).toBeVisible({ timeout: 40_000 });
  const before = session();
  // As Firefox does it now and then: neither the word on the WebSocket nor the request leaves.
  await p.evaluate(() => window.addEventListener("pagehide", () => {
    window.fetch = () => new Promise(() => undefined);
    WebSocket.prototype.send = () => undefined;
  }, { capture: true }));
  const began = Date.now();
  await p.reload();
  await expect(through(p)).toBeVisible({ timeout: 20_000 });
  console.log(`connected again ${Date.now() - began} ms after the page was loaded again`);
  expect(session()).not.toBe(before);
  // Without that the server lets nobody in for about 11 s.
  expect(Date.now() - began).toBeLessThan(9_000);
});
