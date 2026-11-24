// SPDX-License-Identifier: SSPL-1.0
//
// Loads the MongoDB Compass web bundle (built by build-compass-web.sh and served from /compass-web/) into an element.
// The bundle is optional: a deployment that did not build it gets a message instead. Nothing here sends a connection
// string anywhere: the one saved connection points at a made-up host, because the proxy ignores the address.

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

type Runtime = {
  React: { createElement: (c: unknown, p: unknown) => unknown };
  ReactDOM: { createRoot: (el: HTMLElement) => { render: (e: unknown) => void; unmount: () => void } };
};

/** A mounted Compass: switch its theme without restarting it, or remove it. */
export interface CompassHandle {
  setDarkMode(dark: boolean): void;
  unmount(): void;
}

/** Mount Compass into `el`. */
export async function mountCompass(el: HTMLElement, darkMode: boolean): Promise<CompassHandle> {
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
  // Rendering the same component with a new `darkMode` updates Compass in place (its state and connection are kept).
  const render = (dark: boolean) => root.render(g.React.createElement(mod.CompassWeb, { orgId: '', projectId: '', darkMode: dark }));
  render(darkMode);
  return { setDarkMode: render, unmount: () => root.unmount() };
}
