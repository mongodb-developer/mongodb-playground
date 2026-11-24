// SPDX-License-Identifier: SSPL-1.0
//
// Loads the MongoDB Compass web bundle (built by build-compass-web.sh and served from /compass-web/) into an element.
// The bundle is optional: a deployment that did not build it gets a message instead. Nothing here sends a connection
// string anywhere: the one saved connection points at a made-up host, because the proxy ignores the address.

import { encodeDoc, sessionTiming, type SessionTiming } from './wire';

/** Where the build script puts the bundle (see build-compass-web.sh). */
export const BASE = '/compass-web';

/** Compass's sandbox connection storage reads and writes this localStorage key (base64 of UTF-8 JSON). */
export const HISTORY_KEY = 'CONNECTIONS_HISTORY_V$';

export const CONNECTION = {
  id: 'playground-sandbox',
  connectionOptions: { connectionString: 'mongodb://playground:27017/?directConnection=true' },
  favorite: { name: 'Playground sandbox' },
  savedConnectionType: 'favorite',
};

const b64 = (s: string) => {
  const bytes = new TextEncoder().encode(s);
  return btoa(String.fromCodePoint(...bytes));
};

/** The saved-connections value Compass reads: exactly one connection, to the sandbox. */
export const connectionHistory = () => b64(JSON.stringify([CONNECTION]));

/** True when this deployment serves the Compass bundle (a missing file falls back to the app's HTML, so check the type). */
export async function bundleAvailable(): Promise<boolean> {
  try {
    const res = await fetch(`${BASE}/compass-web.mjs`, { method: 'HEAD' });
    return res.ok && (res.headers.get('content-type') ?? '').includes('javascript');
  } catch {
    return false;
  }
}

function loadScript(src: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const s = document.createElement('script');
    s.src = src;
    s.onload = () => resolve();
    s.onerror = () => reject(new Error(`could not load ${src}`));
    document.head.appendChild(s);
  });
}

function safeSessionStorage(): RouteStore | null {
  try {
    return sessionStorage;
  } catch {
    return null;
  }
}

type Runtime = {
  React: { createElement: (c: unknown, p: unknown) => unknown };
  ReactDOM: { createRoot: (el: HTMLElement) => { render: (e: unknown) => void; unmount: () => void } };
};

const WS_SUFFIX = '/api/v1/compass/ws';

/** The sandbox session's token lives in this tab's session storage, so a refresh finds its session again (a new tab gets its own). */
const TOKEN_KEY = 'compass-sandbox-session';

function sandboxToken(): string {
  try {
    let t = sessionStorage.getItem(TOKEN_KEY);
    if (!t) {
      t = crypto.randomUUID();
      sessionStorage.setItem(TOKEN_KEY, t);
    }
    return t;
  } catch {
    return crypto.randomUUID(); // storage blocked: the session just will not survive a refresh
  }
}

/** Where this tab left off, as one of Compass's own routes (`/explorer/<connection>/<db>/<collection>/<tab>`). */
const ROUTE_KEY = 'compass-sandbox-route';

/** With nothing saved yet, open the one saved connection straight away (there is only one to choose). */
export const DEFAULT_ROUTE = `/explorer/${CONNECTION.id}`;

/** The slice of `Storage` the history needs (session storage in the page, a plain map in tests). */
export type RouteStore = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

/**
 * A tiny stand-in for the `history` object Compass takes. Compass reads the starting route from it (which is how it knows
 * to connect on its own and reopen the collection you were in) and writes the route back as you move around. The route is
 * kept in this tab's session storage next to the session token, so a refresh lands exactly where you were. It never touches
 * the browser's address bar or back button.
 */
export function createSandboxHistory(store: RouteStore | null) {
  let pathname = DEFAULT_ROUTE;
  try {
    pathname = store?.getItem(ROUTE_KEY) ?? DEFAULT_ROUTE;
  } catch {
    /* storage blocked: start from the default */
  }
  const location = () => ({ pathname, search: '', hash: '', state: null, key: 'sandbox' });
  const set = (to: unknown) => {
    pathname = typeof to === 'string' ? to : String((to as { pathname?: string }).pathname ?? pathname);
    try {
      store?.setItem(ROUTE_KEY, pathname);
    } catch {
      /* storage blocked: the route just will not survive a refresh */
    }
  };
  return {
    get location() {
      return location();
    },
    action: 'REPLACE',
    length: 1,
    push: set,
    replace: set,
    go: () => {},
    goBack: () => {},
    goForward: () => {},
    // Compass asks to block navigation away from the page; the sandbox never navigates, so nothing is ever blocked
    block: (_blocker?: unknown) => () => {},
    listen: (_listener?: unknown) => () => {},
    createHref: (to: { pathname?: string } | string) => (typeof to === 'string' ? to : (to.pathname ?? '')),
  };
}

/** The Compass WebSocket address with this tab's session token (other addresses are left alone). */
function withToken(url: string | URL): string | URL {
  const u = new URL(String(url), location.href);
  if (!u.pathname.endsWith(WS_SUFFIX)) return url;
  u.searchParams.set('session', sandboxToken());
  return u.toString();
}

let activeSocket: WebSocket | null = null;

/** Reset: end the session on the server for good (it drops the sandbox database) and forget the token, so a reload starts fresh. */
export function resetSandbox(): void {
  try {
    if (activeSocket && activeSocket.readyState === WebSocket.OPEN) {
      const header = encodeDoc({ v: 1, sa: 'a', sp: 0, da: 'playground', dp: 0, sz: 0, sandbox: { reset: 1 } });
      activeSocket.send(header);
    }
  } catch {
    /* the server drops an abandoned session after a couple of minutes anyway */
  }
  try {
    sessionStorage.removeItem(TOKEN_KEY);
    sessionStorage.removeItem(ROUTE_KEY);
  } catch {
    /* storage blocked */
  }
}

/** Wrap WebSocket (once) so the page hears the proxy's session countdown on Compass's own connection. */
function trackSession(onTiming: (t: SessionTiming) => void) {
  const w = window as unknown as { __compassSessionTracked?: boolean; WebSocket: typeof WebSocket };
  if (w.__compassSessionTracked) return;
  w.__compassSessionTracked = true;
  const Native = w.WebSocket;
  class Tracked extends Native {
    constructor(url: string | URL, protocols?: string | string[]) {
      super(withToken(url), protocols);
      if (!new URL(String(url), location.href).pathname.endsWith(WS_SUFFIX)) return;
      activeSocket = this;
      let ended = false;
      this.addEventListener('message', (e: MessageEvent) => {
        if (!(e.data instanceof ArrayBuffer)) return;
        const t = sessionTiming(e.data);
        if (t) {
          ended = Boolean(t.ended);
          onTiming(t);
        }
      });
      this.addEventListener('close', () => {
        if (!ended) onTiming({ endsAt: Date.now(), idleAt: Date.now(), ended: 'closed' });
      });
    }
  }
  w.WebSocket = Tracked;
}

/** A mounted Compass: switch its theme without restarting it, or remove it. */
export interface CompassHandle {
  setDarkMode(dark: boolean): void;
  unmount(): void;
}

/** Mount Compass into `el`. */
export async function mountCompass(
  el: HTMLElement,
  darkMode: boolean,
  onTiming: (t: SessionTiming) => void = () => {},
): Promise<CompassHandle> {
  trackSession(onTiming);
  try {
    localStorage.setItem(HISTORY_KEY, connectionHistory());
  } catch {
    /* private mode: Compass starts with no saved connection */
  }
  await loadScript(`${BASE}/react.production.min.js`);
  await loadScript(`${BASE}/react-dom.production.min.js`);
  const g = globalThis as unknown as Runtime & Record<string, unknown>;
  // The bundle takes React from the page, and its sandbox hooks (storage, WebSocket address, preferences) switch on
  // from these flags, which must be set before it loads. See compass-web.patch.
  Object.assign(g, {
    __compassWebSharedRuntime: { React: g.React, ReactDOM: g.ReactDOM },
    __compassWebEnableSandboxStorage: true,
    __compassWebEnableSandboxMultiplexWsOverride: true,
    __compassWebEnableSandboxPreferencesOverride: true,
  });
  const mod = (await import(/* @vite-ignore */ `${BASE}/compass-web.mjs`)) as { CompassWeb: unknown };
  const root = g.ReactDOM.createRoot(el);
  const history = createSandboxHistory(safeSessionStorage());
  // Rendering the same component with a new `darkMode` updates Compass in place (its state and connection are kept).
  const render = (dark: boolean) => root.render(g.React.createElement(mod.CompassWeb, { orgId: '', projectId: '', darkMode: dark, history }));
  render(darkMode);
  return { setDarkMode: render, unmount: () => root.unmount() };
}
