// Shared pieces of the console: buttons, badges, dialogs, tables' empty and loading states.
import { cloneElement, createContext, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { ButtonHTMLAttributes, FormEvent, MouseEvent, ReactElement, ReactNode } from "react";
import { ApiError } from "./api";
import type { DeviceStatus, Session, SessionState } from "./api";
import { Icon } from "./icons";
import { navigate } from "./router";

// ---------------------------------------------------------------- buttons and links

type Variant = "primary" | "secondary" | "tertiary" | "danger" | "danger-quiet";

export function Button({ variant = "secondary", icon, compact, busy, children, ...rest }:
  { variant?: Variant; icon?: string; compact?: boolean; busy?: boolean } & ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button type="button" {...rest} disabled={rest.disabled || busy} aria-busy={busy || undefined}
      className={`button ${variant}${compact ? " compact" : ""}${rest.className ? " " + rest.className : ""}`}>
      {icon && <Icon name={icon} />}
      {children}
    </button>
  );
}

export function IconButton({ icon, label, ...rest }: { icon: string; label: string } & ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button type="button" {...rest} className={`button tertiary icon-only ${rest.className ?? ""}`} aria-label={label} title={label}>
      <Icon name={icon} />
    </button>
  );
}

/** A link inside the console: changes the page without reloading it. */
export function Link({ to, children, className, current, onNavigate }:
  { to: string; children: ReactNode; className?: string; current?: boolean; onNavigate?: () => void }) {
  const click = (e: MouseEvent) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
    e.preventDefault();
    navigate(to);
    onNavigate?.();
  };
  return <a href={to} onClick={click} className={className} aria-current={current ? "page" : undefined}>{children}</a>;
}

export function CopyButton({ value, label = "Copy" }: { value: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      setCopied(false);
    }
  };
  return (
    <button type="button" className="button tertiary icon-only" onClick={copy} aria-label={copied ? "Copied" : label} title={copied ? "Copied" : label}>
      <Icon name={copied ? "check" : "copy"} />
      <span className="sr-only" role="status">{copied ? "Copied" : ""}</span>
    </button>
  );
}

// ---------------------------------------------------------------- badges

type Tone = "success" | "warning" | "danger" | "info" | "offline" | "neutral";

export function Badge({ tone = "neutral", icon, children, title }: { tone?: Tone; icon?: string; children: ReactNode; title?: string }) {
  return <span className={`badge ${tone}`} title={title}>{icon && <Icon name={icon} size={14} />}{children}</span>;
}

const deviceStatuses: Record<DeviceStatus, [Tone, string, string]> = {
  ONLINE: ["success", "check", "Online"],
  BUSY: ["warning", "alert", "Busy"],
  NEEDS_PERMISSION: ["warning", "alert", "Needs permission"],
  UPDATE_REQUIRED: ["warning", "alert", "Update required"],
  OFFLINE: ["offline", "clock", "Offline"],
};
export const deviceStatusNames: [DeviceStatus, string][] = [["ONLINE", "Online"], ["BUSY", "Busy"], ["NEEDS_PERMISSION", "Needs permission"], ["OFFLINE", "Offline"]];

export function DeviceStatusBadge({ status }: { status: DeviceStatus }) {
  const [tone, icon, label] = deviceStatuses[status] ?? deviceStatuses.OFFLINE;
  return <Badge tone={tone} icon={icon}>{label}</Badge>;
}

const sessionStates: Record<SessionState, [Tone, string, string]> = {
  REQUESTED: ["warning", "clock", "Waiting"],
  AWAITING_APPROVAL: ["warning", "clock", "Waiting for approval"],
  AUTHORIZED: ["info", "info", "Approved"],
  NEGOTIATING: ["info", "info", "Connecting"],
  CONNECTED: ["success", "check", "Connected"],
  RECONNECTING: ["warning", "alert", "Reconnecting"],
  ENDED: ["neutral", "check", "Ended"],
  DECLINED: ["danger", "failed", "Declined"],
  EXPIRED: ["neutral", "clock", "Expired"],
  FAILED: ["danger", "failed", "Failed"],
  REVOKED: ["danger", "failed", "Revoked"],
};
export const sessionStateNames = Object.entries(sessionStates).map(([k, v]) => [k, v[2]] as [SessionState, string]);

export function SessionStateBadge({ state }: { state: SessionState }) {
  const [tone, icon, label] = sessionStates[state];
  return <Badge tone={tone} icon={icon}>{label}</Badge>;
}

type Route = NonNullable<Session["route"]>;
/** The ways a session can go, in the words that are shown everywhere. */
export const routes: Record<Route, [string, string]> = {
  direct: ["Direct", "The two computers are connected to each other directly."],
  relay: ["Through the relay", "The connection goes through this server's relay, still encrypted end to end."],
  server: ["Through the server (443)", "Everything goes through this server on its web address, still encrypted end to end."],
  gateway: ["RDP or VNC", "From before 0.11: your server connected to that computer by RDP or VNC."],
};

export function RouteBadge({ route }: { route?: Route }) {
  if (!route) return <span className="muted">Not connected</span>;
  const [label, title] = routes[route];
  return <Badge title={title}>{label}</Badge>;
}

// ---------------------------------------------------------------- forms

/** A labelled form control. The hint or error is its description, not part of its name. */
export function Field({ label, hint, error, children }:
  { label: string; hint?: ReactNode; error?: string; children: ReactElement<{ id?: string; "aria-describedby"?: string; "aria-invalid"?: boolean }> }) {
  const id = useId();
  const note = id + "-note";
  const described = error || hint ? note : undefined;
  return (
    <div className="field">
      <label className="label" htmlFor={id}>{label}</label>
      {cloneElement(children, { id, "aria-describedby": described, ...(error ? { "aria-invalid": true } : {}) })}
      {error ? <span id={note} className="error" role="alert">{error}</span> : hint ? <span id={note} className="hint">{hint}</span> : null}
    </div>
  );
}

export function Check({ label, hint, checked, onChange, disabled }:
  { label: string; hint?: string; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  const id = useId();
  return (
    <div className={`check${disabled ? " disabled" : ""}`}>
      <input id={id} type="checkbox" checked={checked} disabled={disabled} aria-describedby={hint ? id + "-hint" : undefined} onChange={(e) => onChange(e.target.checked)} />
      <div><label htmlFor={id}>{label}</label>{hint && <div id={id + "-hint"} className="muted small">{hint}</div>}</div>
    </div>
  );
}

/** A checkbox without words beside it, for a row of a table. `some`: a part of what it stands for is chosen. */
export function Tick({ label, checked, some = false, onChange }: { label: string; checked: boolean; some?: boolean; onChange: (v: boolean) => void }) {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => { if (box.current) box.current.indeterminate = some; }, [some]);
  return <span className="check"><input ref={box} type="checkbox" aria-label={label} title={label} checked={checked} onChange={(e) => onChange(e.target.checked)} /></span>;
}

export function Segmented<T extends string>({ label, value, options, onChange }:
  { label: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  const name = useId();
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map(([v, text]) => (
        <label key={v}><input type="radio" name={name} checked={value === v} onChange={() => onChange(v)} /><span>{text}</span></label>
      ))}
    </div>
  );
}

export function SearchField({ value, onChange, label }: { value: string; onChange: (v: string) => void; label: string }) {
  return (
    <div className="search">
      <Icon name="search" />
      <input className="input" type="search" value={value} onChange={(e) => onChange(e.target.value)} placeholder={label} aria-label={label} maxLength={128} />
      {value && <IconButton icon="close" label="Clear search" className="clear" onClick={() => onChange("")} />}
    </div>
  );
}

/** Says what went wrong in a form, and keeps what was typed. */
export function FormError({ error }: { error: ApiError | undefined }) {
  if (!error) return null;
  return <div className="banner danger" role="alert"><Icon name="alert" /><span>{error.message}</span></div>;
}

/** Runs a save, remembers the error, and tells whether it is running. */
export function useAction() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const run = useCallback(async (work: () => Promise<void>) => {
    setBusy(true);
    setError(undefined);
    try {
      await work();
      return true;
    } catch (e) {
      setError(e instanceof ApiError ? e : new ApiError(0, "ERROR", "Something went wrong."));
      return false;
    } finally {
      setBusy(false);
    }
  }, []);
  return { busy, error, run, clear: () => setError(undefined) };
}

// ---------------------------------------------------------------- dialogs

export function Dialog({ title, onClose, children, footer, onSubmit, size }:
  { title: string; onClose: () => void; children: ReactNode; footer?: ReactNode; onSubmit?: () => void; size?: "wide" | "side" }) {
  const ref = useRef<HTMLDialogElement>(null);
  const heading = useId();
  useEffect(() => {
    const d = ref.current;
    if (d && !d.open) {
      d.showModal(); // the browser traps focus and returns it on close
      // Start on the safe choice if the dialog names one, otherwise on the first field.
      d.querySelector<HTMLElement>("[data-autofocus], .dialog-body input:not([disabled]), .dialog-body select")?.focus();
    }
    return () => d?.close();
  }, []);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onSubmit?.();
  };
  const body = (
    <>
      <div className="dialog-head">
        <h2 id={heading} className="grow">{title}</h2>
        <IconButton icon="close" label="Close" onClick={onClose} />
      </div>
      <div className="dialog-body">{children}</div>
      {footer && <div className="dialog-foot">{footer}</div>}
    </>
  );
  return (
    <dialog ref={ref} className={size} aria-labelledby={heading} onCancel={(e) => { e.preventDefault(); onClose(); }}
      onClick={(e) => { if (e.target === ref.current) onClose(); }}>
      {onSubmit ? <form onSubmit={submit} noValidate className="dialog-form">{body}</form> : body}
    </dialog>
  );
}

/** Asks before something that cannot be undone. Cancel is the safe default. */
export function Confirm({ title, children, action, danger, onConfirm, onClose }:
  { title: string; children: ReactNode; action: string; danger?: boolean; onConfirm: () => Promise<void>; onClose: () => void }) {
  const { busy, error, run } = useAction();
  return (
    <Dialog title={title} onClose={onClose} footer={
      <>
        <Button onClick={onClose} data-autofocus>Cancel</Button>
        <Button variant={danger ? "danger" : "primary"} busy={busy} onClick={async () => { if (await run(onConfirm)) onClose(); }}>{action}</Button>
      </>
    }>
      <div>{children}</div>
      <FormError error={error} />
    </Dialog>
  );
}

// ---------------------------------------------------------------- menu

export interface MenuItem { label: string; icon?: string; danger?: boolean; disabled?: string | false; onSelect: () => void }

export function Menu({ label, items }: { label: string; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!open) return;
    /** Beside its button, also when the page moves. Above it where there is no room below. */
    const place = () => {
      const [button, menu] = [ref.current?.getBoundingClientRect(), list.current];
      if (!button || !menu) return;
      // It ends where the button ends, and stays inside the page: on a phone the button may stand at the left. Counted
      // from the left edge, as from the right one the scroll bar would count on some systems.
      const most = document.documentElement.clientWidth - menu.offsetWidth - 8;
      menu.style.left = `${Math.max(8, Math.min(button.right - menu.offsetWidth, most))}px`;
      const top = button.bottom + 6;
      menu.style.top = `${top + menu.offsetHeight > window.innerHeight - 8 ? Math.max(8, button.top - 6 - menu.offsetHeight) : top}px`;
    };
    const away = (e: Event) => { if (!ref.current?.contains(e.target as Node)) setOpen(false); };
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    // An older browser has none: then it stands where it is, above what is around it (app.css).
    list.current?.showPopover?.();
    place();
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", esc);
    window.addEventListener("scroll", place, true);
    window.addEventListener("resize", place);
    return () => {
      document.removeEventListener("pointerdown", away); document.removeEventListener("keydown", esc);
      window.removeEventListener("scroll", place, true); window.removeEventListener("resize", place);
    };
  }, [open]);
  return (
    <div className="menu" ref={ref}>
      <button type="button" className="button tertiary icon-only" aria-label={label} title={label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="more" />
      </button>
      {open && (
        <div className="menu-list" role="menu" popover="manual" ref={list}>
          {items.map((item) => (
            <button key={item.label} type="button" role="menuitem" className={item.danger ? "danger" : undefined} disabled={!!item.disabled}
              title={item.disabled || undefined} onClick={() => { setOpen(false); item.onSelect(); }}>
              {item.icon && <Icon name={item.icon} />}{item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- toasts

const ToastContext = createContext<(message: string) => void>(() => {});
export const useToast = () => useContext(ToastContext);

export function Toasts({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<{ id: number; message: string }[]>([]);
  const next = useRef(1);
  const show = useCallback((message: string) => {
    const id = next.current++;
    setItems((list) => [...list, { id, message }]);
    window.setTimeout(() => setItems((list) => list.filter((t) => t.id !== id)), 4000);
  }, []);
  return (
    <ToastContext.Provider value={show}>
      {children}
      <div className="toasts" role="status" aria-live="polite">
        {items.map((t) => <div key={t.id} className="toast"><Icon name="check" /><span>{t.message}</span></div>)}
      </div>
    </ToastContext.Provider>
  );
}

// ---------------------------------------------------------------- page pieces

export function PageHead({ title, sub, children }: { title: string; sub?: ReactNode; children?: ReactNode }) {
  return (
    <div className="page-head">
      <div><h1>{title}</h1>{sub && <p>{sub}</p>}</div>
      {children && <div className="actions">{children}</div>}
    </div>
  );
}

export function Empty({ icon, title, children, action }: { icon: string; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty">
      <span className="tile"><Icon name={icon} size={22} /></span>
      <h3>{title}</h3>
      {children && <p>{children}</p>}
      {action}
    </div>
  );
}

/** Shown in place of a list that could not be loaded at all. */
export function LoadError({ error, retry }: { error: ApiError; retry: () => void }) {
  if (error.status === 403 || error.status === 404) {
    return <Empty icon="lock" title="You do not have access">Ask an owner or admin if you need this.</Empty>;
  }
  return <Empty icon="alert" title="This could not be loaded" action={<Button icon="refresh" onClick={retry}>Try again</Button>}>{error.message}</Empty>;
}

/** Shown above data that is still on screen from before a failed refresh. */
export function StaleNote({ show, retry }: { show: boolean; retry: () => void }) {
  if (!show) return null;
  return (
    <div className="banner warning" role="status">
      <Icon name="alert" />
      <span className="grow">Some information is unavailable. What you see may be out of date.</span>
      <button type="button" className="link" onClick={retry}>Try again</button>
    </div>
  );
}

export function SkeletonRows({ columns, rows = 4 }: { columns: number; rows?: number }) {
  const widths = ["w2", "w1", "w3", "w1", "w2", "w1", "w1"];
  return (
    <>
      {Array.from({ length: rows }, (_, r) => (
        <tr key={r} aria-hidden="true">
          {Array.from({ length: columns }, (_, c) => <td key={c}><span className={`skeleton ${widths[(r + c) % widths.length]}`} /></td>)}
        </tr>
      ))}
    </>
  );
}

export function MoreRows({ list }: { list: { hasMore: boolean; more: () => void; moreBusy: boolean; moreError?: ApiError; items?: unknown[] } }) {
  if (!list.items?.length) return null;
  return (
    <div className="table-foot">
      <span className="num">{list.items.length} shown</span>
      {list.moreError && <span role="alert">{list.moreError.message}</span>}
      {list.hasMore && <Button compact className="right" busy={list.moreBusy} onClick={list.more}>Load more</Button>}
    </div>
  );
}
