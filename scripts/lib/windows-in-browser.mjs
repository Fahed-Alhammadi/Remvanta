// The desktop of a real Windows PC through the server alone, for files-in-browser.mjs (STEPS), run by
// e2e-windows-service.sh. On that PC stands a window of the test (service-test.ps1 window), red, 600 x 400
// from 300, 200 on. What was seen is printed, one thing a line. At a line that starts with "now" the script
// that started this looks at the PC, or changes something there, and then makes the file GO/<last word>, with its answer.
import { existsSync, readFileSync } from "node:fs";

const { GO, SHOTS = "" } = process.env;

export default async function ({ page, screen, canvas, session }) {
  const nap = (ms) => page.waitForTimeout(ms);
  const until = async (what, seconds, ask) => {
    for (const end = Date.now() + seconds * 1000; ; await nap(50)) {
      if (await ask()) return;
      if (Date.now() > end) {
        await canvas.screenshot({ path: "/shots/failed.png" }).catch(() => {});
        throw new Error(`${what}: not within ${seconds} s. The window is ${await colour()}. The page says: ${(await screen.locator("body").innerText()).replace(/\s+/g, " ").slice(0, 400)}`);
      }
    }
  };
  /** The colour in the window, at its right edge: Windows puts its questions in the middle and the Run box at the left. */
  const colour = () => canvas.evaluate((c) => [...c.getContext("2d").getImageData(890, 300, 1, 1).data].slice(0, 3).map((v) => (v > 127 ? 1 : 0)).join(""));
  /** Whether the whole window is seen as it stands. On the page with all windows a small copy of it can lie at any one point. */
  const whole = () => canvas.evaluate((c) => [[310, 210], [890, 210], [310, 590], [890, 590]].every(([x, y]) => { const [r, g, b] = c.getContext("2d").getImageData(x, y, 1, 1).data; return r > 127 && g < 128 && b < 128; }));
  /** The strip at the top that says who is connected: its colour, left of its text. The script clicked on it in a session before this. */
  const banner = () => canvas.evaluate((c) => { const [r, g, b] = c.getContext("2d").getImageData(330, 5, 1, 1).data; return Math.abs(r - 20) < 12 && Math.abs(g - 42) < 12 && Math.abs(b - 80) < 12; });
  const shot = (name) => (SHOTS ? canvas.screenshot({ path: `/shots/${name}.png` }) : undefined);
  const go = async (say, word) => {
    console.log(`now ${say}: ${word}`);
    await until(`the PC's side of "${word}"`, 60, () => existsSync(`${GO}/${word}`));
    return readFileSync(`${GO}/${word}`, "utf8").trim();
  };
  /** Types into Windows' own "Run" box. Only signs that need no Shift. */
  const run = async (line, enter = "Enter") => {
    await screen.keyboard.press("Meta+KeyR");
    await nap(1500);
    await screen.keyboard.press("Control+KeyA");
    await screen.keyboard.type(line, { delay: 40 });
    await nap(300);
    await screen.keyboard.press(enter);
  };
  const RED = "100", GREEN = "010", BLUE = "001", YELLOW = "110";

  await until("the red window", 20, whole);
  await until("the banner", 5, banner);
  console.log("the desktop is seen");
  await shot("through-desktop");

  // Windows' own pages over the whole screen stand above every ordinary window. Here all open windows side by side.
  await screen.locator(".stage").focus();
  await screen.keyboard.press("Meta+Tab");
  await until("the page with all windows", 10, async () => !(await whole()));
  await nap(1500);
  await shot("through-all-windows");
  await until("the banner above Windows' own page", 2, banner);
  await screen.keyboard.press("Escape");
  await until("the red window again", 10, whole);
  await nap(1500); // the page still fades away, and takes a click for itself
  console.log("the banner stands above Windows' own pages");

  /** The place of a point of the PC's screen on the page. */
  const box = await canvas.evaluate((c) => {
    const r = c.getBoundingClientRect();
    const scale = Math.min(r.width / c.width, r.height / c.height);
    return { x: r.x + (r.width - c.width * scale) / 2, y: r.y + (r.height - c.height * scale) / 2, scale };
  });
  const at = (x, y) => [box.x + x * box.scale, box.y + y * box.scale];

  // Windows' on-screen keyboard has the same mark as the banner and stands as high. It is dragged over the banner by its
  // title, left of the banner, and covers it for a second at most.
  await run("osk");
  const place = async (word) => (await go("say where the on-screen keyboard is", word)).split(" ").map(Number);
  const [left, top] = await place("keyboard");
  await screen.mouse.move(...at(left + 150, top + 12));
  await screen.mouse.down();
  await screen.mouse.move(...at(200, 60), { steps: 10 });
  await screen.mouse.move(...at(250, 12), { steps: 10 });
  await nap(300);
  await screen.mouse.up();
  const [x, y, right, bottom] = await place("covered");
  if (!(x < 300 && y < 5 && right > 980 && bottom > 40)) throw new Error(`the on-screen keyboard does not lie over the banner: ${[x, y, right, bottom]}`);
  await until("the banner above the on-screen keyboard", 3, banner);
  let hidden = 0;
  for (let look = 0; look < 40; look++, await nap(100)) hidden += (await banner()) ? 0 : 1;
  await shot("through-keyboard");
  console.log(`the on-screen keyboard covered the banner in ${hidden} of 40 looks`);
  if (hidden > 12) throw new Error("the banner does not stay above the on-screen keyboard");
  await go("close the on-screen keyboard", "closed");
  await until("the red window without the keyboard", 10, async () => (await colour()) === RED);
  console.log("the banner comes back above the on-screen keyboard");

  // The mouse: the window turns yellow when it is clicked, and writes down where.
  await screen.mouse.click(...at(500, 450));
  await until("the click", 10, async () => (await colour()) === YELLOW);
  await run("cmd /c mkdir \\users\\public\\remvanta-typed");
  await go("look for the click and what was typed", "typed");

  // The clipboard of the person signed in there, both ways.
  const text = "through 443, ünïcode too";
  await screen.getByLabel("Clipboard").selectOption("Send text to it");
  const send = screen.getByRole("dialog", { name: "Send text to that computer" });
  await send.getByLabel("Text").fill(text);
  await send.getByRole("button", { name: "Send text" }).click();
  await go("look at the clipboard and put another text there", "clipboard");
  await screen.getByLabel("Clipboard").selectOption("Get its text");
  await screen.getByRole("button", { name: "Copy that text here" }).click({ timeout: 15_000 });
  await nap(300);
  console.log(`from the clipboard there: ${await screen.evaluate(() => navigator.clipboard.readText())}`);

  // Windows' protected screen: the lock and sign-in screens are the same desktop.
  const desktop = await colour();
  await screen.getByLabel("Send keys").selectOption("Ctrl+Alt+Del");
  await until("the protected screen", 15, async () => (await colour()) !== desktop);
  await until("the banner on the protected screen", 5, banner);
  await nap(1500);
  await shot("through-protected");
  await go("the protected screen is seen", "protected");
  await screen.locator(".stage").focus();
  await screen.keyboard.press("Escape");
  await until("the desktop after the protected screen", 15, async () => (await colour()) === desktop);

  // An administrator's question (UAC). It is answered with No.
  await run("notepad", "Control+Shift+Enter");
  await until("the administrator's question", 30, async () => (await colour()) !== desktop);
  await until("the banner beside the question", 5, banner);
  await nap(1500);
  await shot("through-uac");
  await go("the administrator's question is seen", "question");
  await screen.keyboard.press("Escape");
  await until("the desktop after the question", 15, async () => (await colour()) === desktop);
  await screen.keyboard.press("Escape"); // the Run box, which comes back after a No
  await go("nothing was started", "refused");

  // The line stands still for some seconds, and the PC lets go of its screen meanwhile.
  const before = await session();
  if (!before) throw new Error("the server knows of no session before the pause");
  await go("stop the line, make the window green, and let the line go on", "pause");
  const mended = Date.now();
  // Without a way for 30 s the session ends, and the page begins a new one. The line stood still for about 8 s.
  await until("the picture after the pause", 15, async () => (await colour()) === GREEN);
  console.log(`the picture is back ${Date.now() - mended} ms after the pause`);
  await go("make the window blue", "blue");
  await until("the next change", 15, async () => (await colour()) === BLUE);
  let after = "";
  await until("the word of the server", 10, async () => (after = await session()) !== "");
  if (after !== before) throw new Error(`the pause ended session ${before}, and the page began ${after}`);
  console.log("the picture goes on in the same session");
}
