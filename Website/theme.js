// Light or dark: as the device says, until somebody presses the switch. Without this file the page only follows the device.
(() => {
  const root = document.documentElement
  const device = matchMedia('(prefers-color-scheme: dark)')
  let chosen = null
  try { chosen = localStorage.getItem('theme') } catch { /* storage is off */ }
  const dark = () => (chosen ? chosen === 'dark' : device.matches)
  const show = () => {
    if (chosen === 'dark' || chosen === 'light') root.dataset.theme = chosen
    for (const meta of document.querySelectorAll('meta[name="theme-color"]')) meta.content = dark() ? '#090E1C' : '#EAF1FC'
    document.querySelector('.theme')?.setAttribute('aria-label', dark() ? 'Change to light' : 'Change to dark')
  }
  root.classList.add('js')
  show()
  device.addEventListener('change', show)
  document.addEventListener('DOMContentLoaded', () => {
    show()
    document.querySelector('.theme')?.addEventListener('click', () => {
      chosen = dark() ? 'light' : 'dark'
      try { localStorage.setItem('theme', chosen) } catch { /* only for this visit then */ }
      show()
    })
    // The drawing of the two ways a session can go.
    const ways = document.querySelector('.ways')
    for (const button of ways?.querySelectorAll('[data-way]') ?? []) {
      button.addEventListener('click', () => {
        ways.dataset.way = button.dataset.way
        for (const other of ways.querySelectorAll('[data-way]')) other.setAttribute('aria-pressed', String(other === button))
      })
    }
  })
})()
