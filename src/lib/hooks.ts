import { type DependencyList, useCallback, useEffect, useReducer, useRef, useState } from "react";

/** Loads a value, keeping the old one on screen while a newer one is on its way. */
export function useLoad<T>(load: () => Promise<T>, deps: DependencyList): T | undefined {
  const [value, setValue] = useState<T>();
  useEffect(() => {
    let current = true;
    load().then(
      (v) => current && setValue(v),
      () => {},
    );
    return () => {
      current = false;
    };
    // biome-ignore lint: the caller names the dependencies
  }, deps);
  return value;
}

const PAGE = 100;
const KEEP = 12;

/**
 * A long list fetched a page at a time. `key` names the list; `revision` changes when its
 * contents may have, in which case old rows stay until fresh ones arrive.
 */
export function useRows<T>(
  key: string,
  revision: string | number,
  fetch: (offset: number, limit: number) => Promise<T[]>,
) {
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const cache = useRef({ key, pages: new Map<number, T[]>(), fresh: new Set<number>(), revision });
  const range = useRef({ first: 0, last: 0 });
  const fetcher = useRef(fetch);
  fetcher.current = fetch;

  if (cache.current.key !== key) {
    cache.current = { key, pages: new Map(), fresh: new Set(), revision };
  } else if (cache.current.revision !== revision) {
    cache.current = { ...cache.current, fresh: new Set(), revision };
  }

  const request = useCallback((first: number, last: number) => {
    range.current = { first, last };
    const now = cache.current;
    for (let page = Math.floor(first / PAGE); page <= Math.floor(last / PAGE); page++) {
      if (page < 0 || now.fresh.has(page)) continue;
      now.fresh.add(page);
      fetcher.current(page * PAGE, PAGE).then(
        (rows) => {
          if (cache.current.key !== now.key || cache.current.revision !== now.revision) return;
          now.pages.delete(page);
          now.pages.set(page, rows);
          for (const old of now.pages.keys()) {
            if (now.pages.size <= KEEP) break;
            now.pages.delete(old);
            now.fresh.delete(old);
          }
          redraw();
        },
        () => now.fresh.delete(page),
      );
    }
  }, []);

  useEffect(() => request(range.current.first, range.current.last), [key, revision, request]);

  const at = (index: number): T | undefined =>
    cache.current.pages.get(Math.floor(index / PAGE))?.[index % PAGE];
  return { at, request };
}

export function useSize<E extends HTMLElement>() {
  const ref = useRef<E>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () => setSize({ width: element.clientWidth, height: element.offsetHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, size] as const;
}
