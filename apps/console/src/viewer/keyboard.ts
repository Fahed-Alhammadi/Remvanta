// In full screen a browser can hand the page the keys it keeps for itself, such as Escape and
// Alt+Tab. Only Chromium has it, only in full screen and over HTTPS. Ctrl+Alt+Del never comes.

interface KeyboardLock { lock?(codes?: string[]): Promise<void>; unlock?(): void }

const keyboard = (): KeyboardLock | undefined => (navigator as Navigator & { keyboard?: KeyboardLock }).keyboard;

/** True when the page has those keys now. False where the browser has no such thing, or said no. */
export async function lockKeyboard(): Promise<boolean> {
  const lock = keyboard();
  if (!lock?.lock) return false;
  try {
    await lock.lock();
    return true;
  } catch {
    return false;
  }
}

/** Gives the keys back. A lock that is still being asked for is called off too. */
export function unlockKeyboard() {
  keyboard()?.unlock?.();
}
