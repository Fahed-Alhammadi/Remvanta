// A picture of the app's own page on the Windows test PC, for the README and the website:
// the page alone, without the window's frame or the desktop behind it. Used by
// service-test.ps1 (step "shot"), which starts the app with its DevTools port open.
//
//   node shot.mjs <port> <file.png>
import { attach, pageOf } from 'file:///C:/tools/playwright/webview.mjs';

const [port, file] = process.argv.slice(2);
const browser = await attach(Number(port));
try {
  const page = await pageOf(browser);
  // What the window must say on a PC the service shares.
  await page.getByText(/ is connected to /).first().waitFor({ timeout: 30_000 });
  const text = await page.locator('body').innerText();
  for (const wanted of ['Works after a restart and when locked', 'Yes', 'Allow access to this computer']) {
    if (!text.includes(wanted)) throw new Error(`the window does not say "${wanted}": ${text}`);
  }
  for (const wrong of ["Your server's address", 'Set up the service', 'Repair the service', '(app)']) {
    if (text.includes(wrong)) throw new Error(`the window says "${wrong}": ${text}`);
  }
  await page.screenshot({ path: file });
  console.log('taken');
} finally {
  await browser.close();
}
