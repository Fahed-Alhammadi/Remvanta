// Makes the pictures of the README from the screenshots: the header, and the features cut down to
// what they show. Run it from apps/console, which has Playwright and the typeface:
//
//   cd apps/console && pnpm install && node ../../scripts/readme-pictures.mjs
//
// The screenshots come from scripts/e2e-console.sh, e2e-browser-control.sh and e2e-desktop.sh. It also
// makes the picture of the website. A screenshot of another size stops it: every cut below counts on the size.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'

const require = createRequire(pathToFileURL(process.cwd() + '/package.json'))
const { chromium } = require('@playwright/test')
const root = fileURLToPath(new URL('../', import.meta.url))
const url = (path) => pathToFileURL(root + path).href
const inter = pathToFileURL(require.resolve('@fontsource-variable/inter/files/inter-latin-wght-normal.woff2')).href
for (const folder of ['docs/assets', 'Website/screenshots']) mkdirSync(root + folder, { recursive: true })

// The address of a screenshot that must be this wide in pixels. A PNG says its width in the bytes 16 to 19.
const shot = (path, wide) => {
  const has = readFileSync(root + path).readUInt32BE(16)
  if (has !== wide) throw new Error(`${path} is ${has} pixels wide, not ${wide}: take it again, or change the cuts here`)
  return url(path)
}
// The page, the window of a session (1238 wide in CSS pixels), the app and its question.
const CONSOLE = 2880, SESSION = 2476, WINDOW = 560, QUESTION = 460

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
  // A .jpg for the website, which draws the corners itself. A .png and a .webp keep their round corners clear.
  if (file.endsWith('.webp')) {
    const png = (await page.locator('#c').screenshot({ omitBackground: true })).toString('base64')
    const webp = await page.evaluate(async (png) => {
      const image = Object.assign(new Image(), { src: `data:image/png;base64,${png}` })
      await image.decode()
      const canvas = Object.assign(document.createElement('canvas'), { width: image.width, height: image.height })
      canvas.getContext('2d').drawImage(image, 0, 0)
      return canvas.toDataURL('image/webp', 0.92).split(',')[1]
    }, png)
    return writeFileSync(root + file, Buffer.from(webp, 'base64'))
  }
  await page.locator('#c').screenshot(file.endsWith('.jpg') ? { path: root + file, type: 'jpeg', quality: 86 } : { path: root + file, omitBackground: true })
}

// The field of colour of the app: at night behind the header, by day behind the cut pictures.
const NIGHT = `radial-gradient(58% 70% at 12% 6%, rgba(14,165,233,.30), transparent 68%), radial-gradient(52% 70% at 90% 10%, rgba(99,102,241,.34), transparent 66%),
  radial-gradient(52% 70% at 70% 100%, rgba(20,184,166,.24), transparent 68%), radial-gradient(46% 70% at 14% 98%, rgba(37,99,235,.28), transparent 68%), #090E1C`
const DAY = `radial-gradient(52% 80% at 8% 4%, #B4DAFF, transparent 72%), radial-gradient(48% 80% at 96% 2%, #CDCFFF, transparent 72%),
  radial-gradient(52% 80% at 92% 98%, #B2E8EA, transparent 72%), radial-gradient(50% 80% at 14% 100%, #C6D8FF, transparent 72%), #EAF1FC`

// The header: the server introduces the browser and the computer (dashed), the screen goes straight between them.
await draw(`<style>
  #c { position: relative; width: 1280px; height: 520px; border-radius: 26px; overflow: hidden; color: #F8FAFC; background: ${NIGHT} }
  svg { position: absolute; inset: 0 }
  .brand { position: absolute; left: 60px; top: 46px; display: flex; align-items: center; gap: 14px; font-size: 28px; font-weight: 650; letter-spacing: -.02em }
  .brand img { width: 52px; border-radius: 13px; box-shadow: 0 0 0 1px rgba(255,255,255,.16), 0 10px 24px -10px #000 }
  h1 { position: absolute; left: 60px; top: 132px; font-size: 66px; line-height: 68px; letter-spacing: -.045em; font-weight: 700 }
  .lead { position: absolute; left: 60px; top: 290px; width: 380px; font-size: 18px; line-height: 27px; color: #B9C5D8 }
  .you { position: absolute; left: 60px; top: 414px; font-size: 16px; font-weight: 650 }
  .note { position: absolute; font-size: 15px; color: #A9B6CB }
  .server { position: absolute; left: 548px; top: 46px; width: 140px; height: 50px; border-radius: 25px; border: 1px solid rgba(255,255,255,.18);
    background: rgba(40, 56, 94, .62); box-shadow: inset 0 1px 0 rgba(255,255,255,.18), 0 16px 32px -16px #000; display: grid; place-items: center; font-size: 15px; font-weight: 650 }
  .screen { position: absolute; left: 726px; top: 118px; width: 620px; height: 440px; border-radius: 18px; overflow: hidden;
    border: 1px solid rgba(255,255,255,.2); box-shadow: 0 34px 80px -20px #000; background: #fff }
  .screen img { position: absolute; width: 860px; left: 0; top: 0 }
</style>
<div id="c">
  <svg viewBox="0 0 1280 520" fill="none" stroke-linecap="round">
    <g stroke="#8FA3C7" stroke-width="2" stroke-dasharray="3 8"><path d="M514 418V120Q514 71 540 71"/><path d="M696 71H900Q924 71 924 95V112"/></g>
    <path d="M106 425H720" stroke="#4DA6FF" stroke-width="3"/>
    <circle cx="106" cy="425" r="6" fill="#4DA6FF"/><circle cx="720" cy="425" r="6" fill="#4DA6FF"/>
    <circle cx="514" cy="425" r="4" fill="#4DA6FF"/>
  </svg>
  <div class="brand"><img src="${url('Website/favicon.svg')}">Remvanta</div>
  <h1>Your devices.<br>Anywhere.</h1>
  <p class="lead">Remote desktop you host yourself, for your own computers.</p>
  <div class="you">You</div>
  <div class="note" style="left: 106px; top: 440px">the screen, encrypted, straight between the two</div>
  <div class="server">Your server</div>
  <div class="note" style="left: 548px; top: 104px">introduces them</div>
  <div class="screen"><img src="${shot('screenshots/web/14-control.png', SESSION)}"></div>
</div>`, 'docs/assets/header.webp')

// A piece of one console screenshot (1440 wide in CSS pixels): from left, top, this large.
const cut = (path, file, left, top, width, height, wide = CONSOLE) => draw(`<div id="c" style="position: relative; width: ${width}px; height: ${height}px;
  overflow: hidden; border-radius: 14px"><img src="${shot(path, wide)}" style="position: absolute; width: ${wide / 2}px; left: ${-left}px; top: ${-top}px"></div>`, file)
await cut('screenshots/web/14-control.png', 'docs/assets/reach.png', 0, 0, 1238, 640, SESSION)
await cut('screenshots/web/21-files.png', 'docs/assets/files.png', 0, 0, 1238, 600, SESSION)
await cut('screenshots/web/08-audit.png', 'docs/assets/know.png', 286, 66, 1140, 470)

// Two pictures next to each other, each in a half of 555 pixels, from its own top down.
// A window keeps its size and stands in the middle; a card of the web page fills its half.
const pair = (file, height, parts) => draw(`<div id="c" style="width: 1192px; padding: 26px; display: flex; gap: 26px; background: #D9E7FB; border-radius: 18px">
  ${parts.map(({ src, width }) => `<div style="position: relative; flex: 1; height: ${height}px; overflow: hidden; border-radius: 14px; background: #F4F8FF;
    box-shadow: 0 0 0 1px rgba(24,52,110,.12), 0 20px 40px -22px rgba(24,60,140,.5)"><img src="${src}" style="position: absolute; top: 0; width: ${width ? width + 'px' : '100%'}; left: 50%; transform: translateX(-50%)"></div>`).join('')}
</div>`, file)
const appWindow = (path, width = WINDOW) => ({ src: shot(path, width), width })
// Both halves must come from one run: they show the same code. Never change a code in a picture.
await pair('docs/assets/add.png', 300, [appWindow('screenshots/desktop/linux/02-waiting.png'), { src: url('screenshots/web/22-accept.png') }])
await pair('docs/assets/decide.png', 274, [appWindow('screenshots/desktop/linux/03-connected.png'), appWindow('screenshots/desktop/linux/05-request.png', QUESTION)])

// The website: the list of computers by day and at night, a computer in use, and three cuts. Its page draws the corners itself.
const site = (path, file, left, top, width, height, wide, scale = 1) => draw(`<div id="c" style="position: relative; width: ${width * scale}px; height: ${height * scale}px;
  overflow: hidden"><img src="${shot(path, wide)}" style="position: absolute; width: ${(wide / 2) * scale}px; left: ${-left * scale}px; top: ${-top * scale}px"></div>`, `Website/screenshots/${file}.jpg`)
await site('screenshots/web/03-devices.png', 'devices-light', 0, 0, 1440, 900, CONSOLE, 0.8)
await site('screenshots/web/09-devices-dark.png', 'devices-dark', 0, 0, 1440, 900, CONSOLE, 0.8)
await site('screenshots/web/14-control.png', 'session', 0, 0, 1238, 773.75, SESSION, 1152 / 1238)
await site('screenshots/web/30-users.png', 'users', 286, 66, 1140, 470, CONSOLE)
await site('screenshots/web/21-files.png', 'files', 638, 50, 600, 400, SESSION)
await draw(`<div id="c" style="position: relative; width: 600px; height: 400px; overflow: hidden; background: ${DAY}">
  <div style="position: absolute; left: 28px; top: 28px; width: 400px; height: 147px; overflow: hidden; border-radius: 16px; box-shadow: 0 0 0 1px rgba(24,52,110,.12), 0 20px 40px -22px rgba(24,60,140,.5)">
    <img src="${shot('screenshots/desktop/linux/02-waiting.png', WINDOW)}" style="width: 400px"></div>
  <img src="${shot('screenshots/web/22-accept.png', 1200)}" style="position: absolute; right: 28px; bottom: 34px; width: 430px; border-radius: 16px; box-shadow: 0 0 0 1px rgba(24,52,110,.14), 0 24px 44px -18px rgba(24,60,140,.6)">
</div>`, 'Website/screenshots/accept.jpg')

// What a chat or a social network shows for a link to the website.
await draw(`<div id="c" style="position: relative; width: 800px; height: 420px; overflow: hidden; color: #F8FAFC; background: ${NIGHT}">
  <div style="position: absolute; left: 44px; top: 40px; display: flex; align-items: center; gap: 12px; font-size: 24px; font-weight: 650"><img src="${url('Website/favicon.svg')}" style="width: 44px; border-radius: 11px">Remvanta</div>
  <div style="position: absolute; left: 44px; top: 128px; font-size: 54px; line-height: 56px; letter-spacing: -.045em; font-weight: 700">Your devices.<br>Anywhere.</div>
  <div style="position: absolute; left: 44px; top: 262px; width: 290px; font-size: 18px; line-height: 27px; color: #B9C5D8">Remote desktop you host yourself, for your own computers.</div>
  <img src="${shot('screenshots/web/09-devices-dark.png', CONSOLE)}" style="position: absolute; left: 416px; top: 74px; width: 640px; border-radius: 16px; box-shadow: 0 0 0 1px rgba(255,255,255,.18), 0 30px 70px -20px #000">
</div>`, 'Website/preview.jpg')

await browser.close()
