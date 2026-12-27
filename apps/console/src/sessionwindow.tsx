import type { MouseEvent, ReactNode } from "react";
import { navigate } from "./router";

// Each computer opens in a window of its own, so that the page with the list stays and several can stand side by side.

declare global {
  interface Window {
    /** Set while this window has a session, or makes one. */
    remvantaOpen?: boolean;
  }
}

const pathOf = (id: string) => `/devices/${id}/connect`;
const NAME = "remvanta-";

/**
 * Opens the window for a computer, or brings the one it has to the front. False when the browser does not let it:
 * the page then shows the computer itself.
 */
export function openSession(id: string): boolean {
  // A phone has no windows. A new tab there only hides the way back.
  if (window.matchMedia?.("(pointer: coarse) and (max-width: 900px)").matches) return false;
  const { availWidth, availHeight } = window.screen;
  const width = Math.min(1440, Math.round(availWidth * 0.86)), height = Math.min(980, Math.round(availHeight * 0.88));
  const place = `popup,width=${width},height=${height},left=${Math.round((availWidth - width) / 2)},top=${Math.round((availHeight - height) / 3)}`;
  // Without an address the browser gives the window of that name as it is: a session in it goes on.
  const there = window.open("", NAME + id, place);
  if (!there) return false;
  try {
    if (there.location.pathname !== pathOf(id)) there.location.replace(new URL(pathOf(id), window.location.href));
    // Its session is over, or somebody else signed in since: Connect means a new one.
    else if (!there.remvantaOpen) there.location.reload();
  } catch {
    // Somebody went elsewhere in it, where this page may not look.
    there.location.href = new URL(pathOf(id), window.location.href).href;
  }
  there.focus();
  return true;
}

/** Whether this page is such a window, which can be closed. */
export const inOwnWindow = () => window.name.startsWith(NAME);

/** The link to a computer's screen. With Control or Command, or the middle button, it opens in a tab as any link. */
export function ConnectLink({ id, className, children }: { id: string; className: string; children: ReactNode }) {
  const click = (e: MouseEvent) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
    e.preventDefault();
    if (!openSession(id)) navigate(pathOf(id));
  };
  return <a href={pathOf(id)} onClick={click} className={className}>{children}</a>;
}
