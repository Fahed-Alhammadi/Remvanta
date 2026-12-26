// The small parts several pages are made of.
import { useEffect, useId, useRef } from "react";
import type { RefObject } from "react";

/** What people call this kind of computer. */
export const thisComputer = navigator.userAgent.includes("Mac") ? "this Mac" : navigator.userAgent.includes("Windows") ? "this PC" : "this computer";
export const onWindows = navigator.userAgent.includes("Windows");
/** The name of the main page, for the way back to it. */
export const mainPage = `T${thisComputer.slice(1)}`;

/** `off`: it cannot be changed now. It keeps the keyboard, which a disabled one would lose. */
export function Switch({ label, checked, off, onChange }: { label: string; checked: boolean; off?: boolean; onChange: (on: boolean) => void }) {
  return <input type="checkbox" role="switch" className="switch" aria-label={label} checked={checked} aria-disabled={off || undefined} onChange={(e) => { if (!off) onChange(e.target.checked); }} />;
}

/**
 * When the control that had the keyboard is gone, the keyboard goes to what came in its place, or
 * to the title, and not to the top of the window. What appears by itself never takes it.
 */
export function useKeptFocus<T extends HTMLElement>(changes: string): RefObject<T | null> {
  const place = useRef<T>(null);
  const before = useRef(changes);
  // Looked at while the old controls are still there: once they are gone nothing says who had it.
  const had = place.current?.contains(document.activeElement) ?? false;
  useEffect(() => {
    if (before.current === changes) return;
    before.current = changes;
    if (!had) return;
    const has = document.activeElement;
    if (has && has !== document.body && has !== place.current) return;
    const next = place.current?.querySelector<HTMLElement>("button.primary") ?? place.current ?? document.querySelector<HTMLElement>("h1");
    next?.focus({ preventScroll: true });
  }, [changes, had]);
  return place;
}

/** One more question before something that matters. The system's own dialog keeps the keyboard inside and closes on Escape. */
export function Confirm({ title, text, action, danger, onConfirm, onClose }: { title: string; text: string; action: string; danger?: boolean; onConfirm: () => void; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => { if (!dialog.current?.open) dialog.current?.showModal(); }, []);
  return (
    <dialog ref={dialog} className="confirm" role="alertdialog" aria-labelledby={`${id}-title`} aria-describedby={`${id}-text`} onClose={onClose}>
      <h2 id={`${id}-title`}>{title}</h2>
      <p id={`${id}-text`}>{text}</p>
      <div className="row end">
        <button className="button secondary" autoFocus onClick={onClose}>Cancel</button>
        <button className={`button ${danger ? "danger" : "primary"}`} onClick={() => { onConfirm(); onClose(); }}>{action}</button>
      </div>
    </dialog>
  );
}
