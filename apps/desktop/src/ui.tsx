// The small parts several pages are made of.
export function Row({ title, children }: { title: string; children: React.ReactNode }) {
  return <div className="setting"><span className="setting-title">{title}</span><span className="setting-value">{children}</span></div>;
}

export function Switch({ label, checked, onChange }: { label: string; checked: boolean; onChange: (on: boolean) => void }) {
  return <input type="checkbox" role="switch" className="switch" aria-label={label} checked={checked} onChange={(e) => onChange(e.target.checked)} />;
}

export function Confirm({ title, text, action, danger, onConfirm, onClose }: { title: string; text: string; action: string; danger?: boolean; onConfirm: () => void; onClose: () => void }) {
  return (
    <div className="dialog-backdrop" role="presentation">
      <div className="dialog" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby="confirm-text">
        <h2 id="confirm-title">{title}</h2>
        <p id="confirm-text">{text}</p>
        <div className="row end">
          <button className="button secondary" autoFocus onClick={onClose}>Cancel</button>
          <button className={`button ${danger ? "danger" : "primary"}`} onClick={() => { onConfirm(); onClose(); }}>{action}</button>
        </div>
      </div>
    </div>
  );
}
