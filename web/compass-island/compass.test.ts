// SPDX-License-Identifier: SSPL-1.0
import { describe, expect, it } from 'vitest';
import { CONNECTION, DEFAULT_ROUTE, connectionHistory, createSandboxHistory } from './compass';

describe('compass', () => {
  it('saves exactly one connection, in the encoding Compass reads', () => {
    const bytes = Uint8Array.from(atob(connectionHistory()), (c) => c.codePointAt(0) ?? 0);
    const saved = JSON.parse(new TextDecoder().decode(bytes));
    expect(saved).toEqual([CONNECTION]);
  });

  it('points at a made-up host with no credentials, so there is nothing secret to send anywhere', () => {
    const uri = CONNECTION.connectionOptions.connectionString;
    expect(uri).toMatch(/^mongodb:\/\/playground:27017\//);
    expect(uri).not.toMatch(/@/);
  });

  const fakeStore = () => {
    const m = new Map<string, string>();
    return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k), m };
  };

  it('starts on the one saved connection, so Compass connects by itself', () => {
    expect(createSandboxHistory(fakeStore()).location.pathname).toBe(DEFAULT_ROUTE);
    expect(DEFAULT_ROUTE).toBe(`/explorer/${CONNECTION.id}`);
    expect(createSandboxHistory(null).location.pathname).toBe(DEFAULT_ROUTE);
  });

  it('remembers where you were, so a refresh lands in the same place', () => {
    const store = fakeStore();
    const h = createSandboxHistory(store);
    h.replace('/explorer/playground-sandbox/playground/people/find');
    expect(h.location.pathname).toBe('/explorer/playground-sandbox/playground/people/find');
    // a new page (a refresh) reads it back
    expect(createSandboxHistory(store).location.pathname).toBe('/explorer/playground-sandbox/playground/people/find');
    h.push({ pathname: '/explorer' });
    expect(createSandboxHistory(store).location.pathname).toBe('/explorer');
  });

  it('never blocks or listens: the sandbox does not touch the browser history', () => {
    const h = createSandboxHistory(fakeStore());
    expect(typeof h.block(() => true)).toBe('function');
    expect(() => h.block(() => true)()).not.toThrow();
    expect(typeof h.listen(() => {})).toBe('function');
    expect(h.createHref({ pathname: '/x' })).toBe('/x');
  });
});
