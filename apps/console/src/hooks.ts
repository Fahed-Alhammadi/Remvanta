import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "./api";

export interface Loaded<T> {
  data: T | undefined;
  error: ApiError | undefined;
  /** True until the first answer. */
  loading: boolean;
  /** True when the data shown is from before a failed refresh. */
  stale: boolean;
  reload: () => void;
}

/**
 * Loads data and keeps it fresh. When a refresh fails the last good data stays on screen,
 * marked stale. With refreshMs the data is loaded again on that interval while the tab is
 * visible.
 */
export function useLoad<T>(load: () => Promise<T>, deps: unknown[], refreshMs = 0): Loaded<T> {
  const [state, setState] = useState<{ data?: T; error?: ApiError; loading: boolean }>({ loading: true });
  const [tick, setTick] = useState(0);
  const latest = useRef(0);
  const loader = useRef(load);
  loader.current = load;

  useEffect(() => {
    setState({ loading: true });
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);

  useEffect(() => {
    const id = ++latest.current;
    loader.current().then(
      (data) => { if (id === latest.current) setState({ data, loading: false }); },
      (error: unknown) => {
        if (id !== latest.current) return;
        const e = error instanceof ApiError ? error : new ApiError(0, "ERROR", "Something went wrong.");
        setState((old) => ({ data: old.data, error: e, loading: false }));
      },
    );
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, tick]);

  useEffect(() => {
    if (!refreshMs) return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") setTick((t) => t + 1);
    }, refreshMs);
    return () => window.clearInterval(timer);
  }, [refreshMs]);

  const reload = useCallback(() => setTick((t) => t + 1), []);
  return { data: state.data, error: state.error, loading: state.loading, stale: !!state.error && state.data !== undefined, reload };
}

/** The value, a little later: for search fields that should not ask the server on every key. */
export function useDebounced<T>(value: T, ms = 300): T {
  const [late, setLate] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setLate(value), ms);
    return () => window.clearTimeout(timer);
  }, [value, ms]);
  return late;
}

/** A list that grows with "Load more", following the server's cursor. */
export function usePaged<T>(path: (cursor: string | undefined) => Promise<{ items: T[]; next_cursor?: string }>, deps: unknown[], refreshMs = 0) {
  const [extra, setExtra] = useState<{ items: T[]; next?: string; started: boolean; error?: ApiError; busy: boolean }>({ items: [], started: false, busy: false });
  const first = useLoad(() => path(undefined), deps, refreshMs);
  // Which filter the list is showing, counted up when it changes. An answer to "Load more"
  // that was asked under an earlier filter is dropped: its rows belong to another list.
  const filter = useRef({ deps, count: 0 });
  if (filter.current.deps.length !== deps.length || filter.current.deps.some((d, i) => !Object.is(d, deps[i]))) {
    filter.current = { deps, count: filter.current.count + 1 };
  }
  useEffect(() => {
    setExtra({ items: [], started: false, busy: false });
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  const cursor = extra.started ? extra.next : first.data?.next_cursor;
  const more = async () => {
    if (!cursor) return;
    const asked = filter.current.count;
    setExtra((e) => ({ ...e, busy: true, error: undefined }));
    try {
      const page = await path(cursor);
      if (asked !== filter.current.count) return;
      setExtra((e) => ({ items: [...e.items, ...page.items], next: page.next_cursor, started: true, busy: false }));
    } catch (error) {
      if (asked !== filter.current.count) return;
      setExtra((e) => ({ ...e, busy: false, error: error instanceof ApiError ? error : new ApiError(0, "ERROR", "Something went wrong.") }));
    }
  };
  // A refresh replaces the first page only; rows already loaded below it stay.
  const seen = new Set((first.data?.items ?? []).map((i) => (i as { id?: string }).id));
  const items = first.data ? [...first.data.items, ...extra.items.filter((i) => !seen.has((i as { id?: string }).id))] : undefined;
  return { ...first, items, hasMore: !!cursor, more, moreBusy: extra.busy, moreError: extra.error };
}
