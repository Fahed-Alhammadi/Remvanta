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
  await page.getByText(/^Connected/).first().waitFor({ timeout: 30_000 });
  // The card that shows the service's state, alone: its heading's own box.
  await page.getByRole('heading', { name: 'This PC', exact: true }).locator('..').screenshot({ path: file });
  console.log('taken');
} finally {
  await browser.close();
}
