// Makes the pictures of the README from the screenshots: the header, and the features cut down to
// what they show. Run it from apps/console, which has Playwright and the typeface:
//
//   cd apps/console && pnpm install && node ../../scripts/readme-pictures.mjs
//
// The screenshots come from scripts/e2e-console.sh and scripts/e2e-desktop.sh.
import { mkdirSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'

const require = createRequire(pathToFileURL(process.cwd() + '/package.json'))
const { chromium } = require('@playwright/test')
const root = fileURLToPath(new URL('../', import.meta.url))
const url = (path) => pathToFileURL(root + path).href
const inter = pathToFileURL(require.resolve('@fontsource-variable/inter/files/inter-latin-wght-normal.woff2')).href
mkdirSync(root + 'docs/assets', { recursive: true })

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 1.5 })
await page.goto(url('Website/privacy.html')) // a page of this folder, so that local files may be shown

const draw = async (html, file) => {
  await page.setContent(`<style>
    @font-face { font-family: Inter; src: url(${inter}); font-weight: 100 900 }
    * { box-sizing: border-box; margin: 0 }
    body { background: transparent; font-family: Inter; -webkit-font-smoothing: antialiased }
  </style>${html}`, { waitUntil: 'load' })
  await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((image) => image.decode())]))
  await page.locator('#c').screenshot({ path: root + 'docs/assets/' + file, omitBackground: true })
}

// The header: the server introduces two computers (dashed), the screen goes straight between them.
await draw(`<style>
  #c { position: relative; width: 1280px; height: 520px; background: #171B22; border-radius: 22px; overflow: hidden; color: #fff }
  svg { position: absolute; inset: 0 }
  .brand { position: absolute; left: 60px; top: 48px; display: flex; align-items: center; gap: 14px; font-size: 28px; font-weight: 600 }
  .brand img { width: 50px; border-radius: 12px; outline: 1px solid #353C45 }
  h1 { position: absolute; left: 60px; top: 136px; font-size: 62px; line-height: 66px; letter-spacing: -.03em; font-weight: 650 }
  .lead { position: absolute; left: 60px; top: 290px; width: 380px; font-size: 18px; line-height: 27px; color: #B4BDC9 }
  .you { position: absolute; left: 60px; top: 414px; font-size: 16px; font-weight: 600 }
  .note { position: absolute; font-size: 15px; color: #9CA3AF }
  .server { position: absolute; left: 548px; top: 48px; width: 132px; height: 46px; border-radius: 11px; border: 1.5px solid #4B5563;
    background: #222831; display: grid; place-items: center; font-size: 15px; font-weight: 600 }
  .screen { position: absolute; left: 726px; top: 118px; width: 620px; height: 440px; border-radius: 14px; overflow: hidden;
    border: 1px solid #4B5563; box-shadow: 0 30px 80px -20px #000; background: #fff }
  .screen img { position: absolute; width: 912px; left: -154px; top: -80px }
</style>
<div id="c">
  <svg viewBox="0 0 1280 520" fill="none" stroke-linecap="round">
    <g stroke="#6B7280" stroke-width="2" stroke-dasharray="3 8"><path d="M514 418V120Q514 71 540 71"/><path d="M688 71H900Q924 71 924 95V112"/></g>
    <path d="M106 425H720" stroke="#82B1FF" stroke-width="3"/>
    <circle cx="106" cy="425" r="6" fill="#82B1FF"/><circle cx="720" cy="425" r="6" fill="#82B1FF"/>
    <circle cx="514" cy="425" r="4" fill="#82B1FF"/>
  </svg>
  <div class="brand"><img src="${url('Website/favicon.svg')}">Remvanta</div>
  <h1>Your devices.<br>Anywhere.</h1>
  <p class="lead">Remote desktop you host yourself, for your own computers.</p>
  <div class="you">You</div>
  <div class="note" style="left: 106px; top: 440px">the screen, encrypted, straight between the two</div>
  <div class="server">Your server</div>
  <div class="note" style="left: 548px; top: 104px">introduces them</div>
  <div class="screen"><img src="${url('screenshots/web/14-control.png')}"></div>
</div>`, 'header.png')

// A piece of one console screenshot (1440 wide in CSS pixels): from left, top, this large.
const cut = (shot, file, left, top, width, height) => draw(`<div id="c" style="position: relative; width: ${width}px; height: ${height}px;
  overflow: hidden; border-radius: 14px"><img src="${url(shot)}" style="position: absolute; width: 1440px; left: ${-left}px; top: ${-top}px"></div>`, file)
await cut('screenshots/web/14-control.png', 'reach.png', 248, 138, 1176, 560)
await cut('screenshots/web/08-audit.png', 'know.png', 248, 90, 1176, 440)

// Two pieces of the app's windows (980 wide) next to each other. The last number is how much of it to show.
const pair = (file, height, parts) => draw(`<div id="c" style="width: 1192px; padding: 26px; display: flex; gap: 26px; background: #E4E7EB; border-radius: 14px">
  ${parts.map(([shot, width, left, top, show = height]) => `<div style="position: relative; flex: 1; height: ${height}px; overflow: hidden; border-radius: 10px; background: #F5F6F8;
    border: 1px solid #DCE0E5"><div style="position: relative; height: ${show}px; overflow: hidden"><img src="${url(shot)}"
    style="position: absolute; width: ${width}px; left: ${-left}px; top: ${-top}px"></div></div>`).join('')}
</div>`, file)
await pair('decide.png', 262, [['screenshots/desktop/linux/04-this-computer.png', 740, 98, 320, 180], ['screenshots/desktop/linux/05-request.png', 460, -42, 4]])
await pair('direct.png', 246, [['screenshots/desktop/linux/09-direct-this-computer.png', 740, 98, 92], ['screenshots/desktop/linux/10-direct-computers.png', 740, 98, 46]])

await browser.close()
