export interface Crumb { label: string; path: string }

/** The folders a path goes through, each with the path that opens it. The computer says a path in its own way: /home/me, C:\Users\me or \\server\share\me. */
export function crumbs(path: string): Crumb[] {
  // On Linux and a Mac a name may hold a backslash.
  if (path.startsWith("/")) {
    const names = path.split("/").filter(Boolean);
    return [{ label: "/", path: "/" }, ...names.map((label, i) => ({ label, path: "/" + names.slice(0, i + 1).join("/") }))];
  }
  const names = path.split("\\").filter(Boolean);
  // A folder that another computer shares begins with both names: neither can be opened alone.
  if (path.startsWith("\\\\")) {
    const [server, share, ...rest] = names;
    const root = `\\\\${[server, share].filter(Boolean).join("\\")}`;
    return [{ label: root, path: root }, ...rest.map((label, i) => ({ label, path: [root, ...rest.slice(0, i + 1)].join("\\") }))];
  }
  // A drive alone is the folder that is open on it. Its top is C:\.
  return names.map((label, i) => ({ label, path: i === 0 && label.endsWith(":") ? `${label}\\` : names.slice(0, i + 1).join("\\") }));
}
