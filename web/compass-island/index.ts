// SPDX-License-Identifier: SSPL-1.0
//
// MongoDB Compass Online island. WORK IN PROGRESS: the page shows the sandbox proxy check; the Compass interface itself is not
// here yet. The rest of the app (Apache-2.0) talks to this directory only through `mount()` below, and loads it with a
// dynamic import so it is a separate lazy chunk. See README.md and NOTICE in this directory before adding anything here.

import { mount as svelteMount, unmount } from 'svelte';
import CompassPage from './CompassPage.svelte';

/** The limits the page lists (a subset of `GET /api/v1/limits`). */
export interface IslandLimits {
  maxCollections: number;
  maxDocsPerCollection: number;
  maxTimeMs: number;
  maxIndexesPerCollection: number;
}

export interface IslandOptions {
  limits?: IslandLimits | null;
  darkMode?: boolean;
  /** Link to download the free MongoDB Compass desktop app, already carrying the UTM parameters. */
  downloadUrl?: string;
}

/** A mounted island: follow the site theme, or remove it. */
export interface IslandHandle {
  setDarkMode(dark: boolean): void;
  unmount(): void;
}

/** Mount the island into `el`. */
export function mount(el: HTMLElement, opts: IslandOptions = {}): IslandHandle {
  const app = svelteMount(CompassPage, {
    target: el,
    props: { limits: opts.limits ?? null, darkMode: opts.darkMode ?? false, downloadUrl: opts.downloadUrl ?? '' },
  });
  return {
    setDarkMode: (dark) => app.setDarkMode(dark),
    unmount: () => void unmount(app),
  };
}
