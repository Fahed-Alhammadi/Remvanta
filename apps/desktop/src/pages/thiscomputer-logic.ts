// What the page about this computer says. No drawing here.

/** What the system lets the app do: each "granted", "denied" or "unknown". */
export interface Permissions { system: string; screen: string; control: string }

export interface PermissionRow { name: "screen" | "control"; title: string; allowed: boolean; why: string }

const ROWS: Omit<PermissionRow, "allowed">[] = [
  { name: "screen", title: "Screen recording", why: "Without it people who connect see a black screen." },
  { name: "control", title: "Accessibility", why: "Without it people who connect can look but not use the mouse and keyboard." },
];

/**
 * The permissions to show. A Mac asks for both, so both are listed with how they stand.
 * Elsewhere only what is refused is worth a line.
 */
export function permissionRows(permissions: Permissions): PermissionRow[] {
  return ROWS.filter((row) => permissions[row.name] === "denied" || (permissions.system === "macos" && permissions[row.name] === "granted"))
    .map((row) => ({ ...row, allowed: permissions[row.name] === "granted" }));
}
