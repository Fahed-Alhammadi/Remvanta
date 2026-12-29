import { useSyncExternalStore } from "react";

// Light, dark, or as this computer is set. public/theme.js does the same before the page is drawn.

export type Appearance = "system" | "light" | "dark";
const key = "remvanta.appearance";
const listeners = new Set<() => void>();
/** Where nothing can be stored (private browsing) the choice lasts until the tab closes. */
let chosen: Appearance | undefined;

const system = () => (window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light");

export function appearance(): Appearance {
  if (chosen) return chosen;
  try {
    const v = localStorage.getItem(key);
    return v === "light" || v === "dark" ? v : "system";
  } catch {
    return "system";
  }
}

/** What is shown now. */
export const theme = (): "light" | "dark" => { const a = appearance(); return a === "system" ? system() : a; };

function show() {
  document.documentElement.dataset.theme = theme();
  for (const tell of listeners) tell();
}

export function setAppearance(v: Appearance) {
  chosen = v;
  try {
    if (v === "system") localStorage.removeItem(key);
    else localStorage.setItem(key, v);
  } catch {
    // It stays in `chosen`.
  }
  show();
}

/** From the start of the page on: also the sign-in and a session's window follow the system, and what is chosen in another tab. */
export function followTheme() {
  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", show);
  window.addEventListener("storage", (e) => { if (e.key === key || e.key === null) { chosen = undefined; show(); } });
}

function subscribe(tell: () => void) {
  listeners.add(tell);
  return () => { listeners.delete(tell); };
}

export const useAppearance = () => useSyncExternalStore(subscribe, appearance);
export const useTheme = () => useSyncExternalStore(subscribe, theme);
