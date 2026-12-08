// The page's store and the small hooks around it.

import { useEffect, useState, useSyncExternalStore } from 'react';
import { AppStore } from '../chain/store.ts';
import type { AppState } from '../chain/store.ts';
import type { Loaded } from '../chain/loader.ts';
import { parseRoute } from '../logic/links.ts';
import type { Route } from '../logic/links.ts';

/** The one store of the page. */
export const store = new AppStore();

export function useAppState(): AppState {
  return useSyncExternalStore(store.subscribe, store.getState);
}

/**
 * The cluster's clock now, in seconds: the clock as it was read, plus the time that has
 * passed in the browser since. It ticks every second. null until the chain was read.
 */
export function useClusterNow(loaded: Loaded | null): bigint | null {
  const [, setTick] = useState(0);
  useEffect(() => {
    const id = window.setInterval(() => setTick((t) => t + 1), 1_000);
    return () => window.clearInterval(id);
  }, []);
  if (loaded === null) return null;
  const passed = Math.max(0, Math.floor((Date.now() - loaded.loadedAtMs) / 1_000));
  return loaded.snapshot.clusterNow + BigInt(passed);
}

/** The route in the part of the address after #. */
export function useRoute(): Route {
  const [route, setRoute] = useState<Route>(() => parseRoute(window.location.hash));
  useEffect(() => {
    const onChange = (): void => {
      setRoute(parseRoute(window.location.hash));
      window.scrollTo(0, 0);
    };
    window.addEventListener('hashchange', onChange);
    return () => window.removeEventListener('hashchange', onChange);
  }, []);
  return route;
}
