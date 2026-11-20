// SPDX-License-Identifier: SSPL-1.0
//
// Compass Online island. WORK IN PROGRESS: this is a stub that renders nothing.
//
// The rest of the app (Apache-2.0) talks to this directory only through `mount()` below, and loads it with a dynamic
// import so it is a separate lazy chunk. See README.md and NOTICE in this directory before adding anything here.

export interface IslandOptions {
  /** Dark theme, to match the host page. */
  darkMode?: boolean;
}

/** Mount the island into `el`. Returns a function that unmounts it. */
export function mount(_el: HTMLElement, _opts: IslandOptions = {}): () => void {
  return () => {};
}
