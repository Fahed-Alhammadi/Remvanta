// The small parts several pages are made of.
import { useEffect, useId, useRef } from "react";

/** What people call this kind of computer. */
export const thisComputer = navigator.userAgent.includes("Mac") ? "this Mac" : navigator.userAgent.includes("Windows") ? "this PC" : "this computer";
export const onWindows = navigator.userAgent.includes("Windows");
/** The name of the main page, for the way back to it. */
export const mainPage = `T${thisComputer.slice(1)}`;

export function Switch({ label, checked, disabled, onChange }: { label: string; checked: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  return <input type="checkbox" role="switch" className="switch" aria-label={label} checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />;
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
