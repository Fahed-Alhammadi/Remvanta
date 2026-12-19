// The host's screens, as it tells them on the `control` data channel
// (contracts/control.md, "Choosing a screen").

export interface RemoteDisplay { id: string; name: string }
export interface DisplayList { displays: RemoteDisplay[]; current: string }

export const ASK_DISPLAYS = JSON.stringify({ t: "displays" });
export const chooseDisplay = (id: string) => JSON.stringify({ t: "display", id });

/** What a screen is called in the list: its place, and the system's name when it has one. */
export const displayLabel = (display: RemoteDisplay, place: number) => (display.name ? `Screen ${place} (${display.name})` : `Screen ${place}`);

/** Reads the host's list. Null for anything an honest host does not send. */
export function parseDisplays(text: string): DisplayList | null {
  if (text.length > 4096) return null;
  let message: unknown;
  try {
    message = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof message !== "object" || message === null || Array.isArray(message)) return null;
  const m = message as Record<string, unknown>;
  if (Object.keys(m).some((key) => key !== "t" && key !== "displays" && key !== "current")) return null;
  if (m.t !== "displays" || !Array.isArray(m.displays) || typeof m.current !== "string" || m.displays.length > 16) return null;
  const displays: RemoteDisplay[] = [];
  for (const item of m.displays) {
    if (typeof item !== "object" || item === null) return null;
    const d = item as Record<string, unknown>;
    if (Object.keys(d).some((key) => key !== "id" && key !== "name")) return null;
    if (typeof d.id !== "string" || !/^[0-9]{1,20}$/.test(d.id)) return null;
    // No control characters, at most 64 characters.
    if (typeof d.name !== "string" || [...d.name].length > 64 || /\p{Cc}/u.test(d.name)) return null;
    displays.push({ id: d.id, name: d.name });
  }
  const known = displays.length === 0 ? m.current === "" : displays.some((d) => d.id === m.current);
  return known ? { displays, current: m.current } : null;
}
