// The `clipboard` data channel (contracts/control.md): plain text, only when the person
// asks, at most 65,536 bytes each way.

export const MAX_CLIPBOARD_BYTES = 65_536;

export type ClipboardAnswer = { t: "ok"; bytes: number } | { t: "text"; text: string } | { t: "error"; code: string };

/** Asks for the text on the computer's clipboard. */
export const GET_CLIPBOARD = JSON.stringify({ t: "get" });

const bytes = (text: string) => new TextEncoder().encode(text).length;

/** Puts this text on the computer's clipboard. Null when there is none or it is too long. */
export function setClipboard(text: string): string | null {
  return text !== "" && bytes(text) <= MAX_CLIPBOARD_BYTES ? JSON.stringify({ t: "set", text }) : null;
}

/** Reads the computer's answer. Null for anything an honest computer does not send. */
export function clipboardAnswer(data: string): ClipboardAnswer | null {
  if (data.length > 200_000) return null;
  let message: unknown;
  try {
    message = JSON.parse(data);
  } catch {
    return null;
  }
  if (typeof message !== "object" || message === null || Array.isArray(message)) return null;
  const m = message as Record<string, unknown>;
  const only = (...names: string[]) => Object.keys(m).every((key) => names.includes(key));
  if (m.t === "ok" && only("t", "bytes") && typeof m.bytes === "number" && Number.isInteger(m.bytes) && m.bytes >= 0) return { t: "ok", bytes: m.bytes };
  if (m.t === "text" && only("t", "text") && typeof m.text === "string" && bytes(m.text) <= MAX_CLIPBOARD_BYTES) return { t: "text", text: m.text };
  if (m.t === "error" && only("t", "code") && typeof m.code === "string" && /^[a-z_]{1,32}$/.test(m.code)) return { t: "error", code: m.code };
  return null;
}
