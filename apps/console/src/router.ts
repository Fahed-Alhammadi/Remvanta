// A very small router on the History API: a path pattern, its parameters, and navigation.
import { useEffect, useSyncExternalStore } from "react";

const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());

function subscribe(listener: () => void) {
  listeners.add(listener);
  window.addEventListener("popstate", listener);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("popstate", listener);
  };
}

export function navigate(to: string, replace = false) {
  if (to === window.location.pathname + window.location.search) return;
  if (replace) window.history.replaceState(null, "", to);
  else window.history.pushState(null, "", to);
  notify();
}

/** The current path and query string. */
export function useLocation(): { path: string; search: string } {
  const href = useSyncExternalStore(subscribe, () => window.location.pathname + "\n" + window.location.search);
  const [path = "/", search = ""] = href.split("\n");
  return { path, search };
}

/** Matches "/devices/:id" against "/devices/abc". Returns the parameters, or null. */
export function match(pattern: string, path: string): Record<string, string> | null {
  const want = pattern.split("/").filter(Boolean);
  const have = path.split("/").filter(Boolean);
  if (want.length !== have.length) return null;
  const params: Record<string, string> = {};
  for (let i = 0; i < want.length; i++) {
    const w = want[i]!;
    const h = have[i]!;
    if (w.startsWith(":")) {
      try {
        params[w.slice(1)] = decodeURIComponent(h);
      } catch {
        return null;
      }
    } else if (w !== h) return null;
  }
  return params;
}

/** Reads and writes filters kept in the query string, so a filtered list can be linked to. */
export function useQueryState(): [URLSearchParams, (changes: Record<string, string>) => void] {
  const { path, search } = useLocation();
  const params = new URLSearchParams(search);
  const set = (changes: Record<string, string>) => {
    const next = new URLSearchParams(search);
    for (const [k, v] of Object.entries(changes)) {
      if (v) next.set(k, v);
      else next.delete(k);
    }
    const s = next.toString();
    navigate(path + (s ? "?" + s : ""), true);
  };
  return [params, set];
}

export function useTitle(title: string) {
  useEffect(() => {
    document.title = title ? `${title} · Remvanta` : "Remvanta";
  }, [title]);
}
