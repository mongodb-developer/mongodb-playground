<!-- SPDX-License-Identifier: SSPL-1.0 -->
<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import { bundleAvailable, mountCompass, resetSandbox, type CompassHandle } from './compass';
  import { checkProxy, type ProxyStatus } from './proxy';
  import { clock, type SessionTiming } from './wire';
  import type { IslandLimits } from './index';

  let {
    limits = null,
    darkMode = false,
    downloadUrl = '',
    onEvent = () => {},
  }: {
    limits?: IslandLimits | null;
    darkMode?: boolean;
    downloadUrl?: string;
    onEvent?: (type: string, extra?: Record<string, string>) => void;
  } = $props();

  let status = $state<ProxyStatus | null>(null);
  let failure = $state('');
  /** null while checking, then whether this deployment serves the Compass bundle. */
  let bundle = $state<boolean | null>(null);
  let compassError = $state('');
  let host = $state<HTMLElement>();
  // starts from the theme at mount time; after that the host page calls setDarkMode()
  let dark = $state(untrack(() => darkMode));
  let compass = $state<CompassHandle | null>(null);
  let notesOpen = $state(false);
  // Compass is built for a laptop screen: below this width its side panel leaves no room for the data
  const narrowQuery = typeof matchMedia === 'function' ? matchMedia('(max-width: 760px)') : null;
  let narrow = $state(narrowQuery?.matches ?? false);
  let tryAnyway = $state(false);
  const wanted = $derived(!narrow || tryAnyway);
  let mounting = false;
  let destroyed = false;
  const onResize = () => (narrow = narrowQuery?.matches ?? false);
  narrowQuery?.addEventListener('change', onResize);
  /** The countdown the proxy reports for the sandbox session (null until Compass connects). */
  let timing = $state<SessionTiming | null>(null);
  let now = $state(Date.now());
  const tick = setInterval(() => (now = Date.now()), 1000);
  onDestroy(() => {
    clearInterval(tick);
    narrowQuery?.removeEventListener('change', onResize);
  });
  const left = $derived(timing ? Math.max(0, timing.endsAt - now) : 0);
  const idleLeft = $derived(timing ? Math.max(0, timing.idleAt - now) : 0);
  const over = $derived(Boolean(timing && (timing.ended || left === 0 || idleLeft === 0)));
  const why = $derived(timing?.ended === 'idle' || (timing && idleLeft === 0 && left > 0) ? 'idle' : timing?.ended === 'closed' ? 'closed' : 'limit');

  /** The host page calls this when the site theme changes. */
  export function setDarkMode(value: boolean) {
    dark = value;
  }

  // follow the site theme: Compass keeps its state and just re-renders
  $effect(() => {
    compass?.setDarkMode(dark);
  });

  /** Reset: tell the server to drop the session's database for good and forget this tab's session, then reload so Compass starts on a fresh, empty one. (A plain refresh keeps the session.) */
  function reset() {
    if (confirm('Reset the sandbox? Everything you created in it is deleted and Compass restarts.')) {
      onEvent('compass_reset');
      resetSandbox();
      // a moment for the reset to reach the server before the connection is closed by the reload
      setTimeout(() => location.reload(), 200);
    }
  }

  // start Compass once it is known to be built in and the screen is wide enough (or the visitor insists)
  $effect(() => {
    if (bundle && wanted && host && !compass && !mounting) {
      mounting = true;
      const theme = untrack(() => dark);
      mountCompass(host, theme, (t) => (timing = t))
        .then(
          (handle) => {
            if (destroyed) handle.unmount();
            else compass = handle;
          },
          (e) => (compassError = e instanceof Error ? e.message : String(e)),
        )
        .finally(() => (mounting = false));
    }
  });

  onMount(() => {
    checkProxy().then(
      (s) => (status = s),
      (e) => (failure = e instanceof Error ? e.message : String(e)),
    );
    bundleAvailable().then((has) => {
      bundle = has;
      onEvent('compass_view', { mode: has ? (narrow ? 'narrow' : 'full') : 'check' });
    });
    return () => {
      destroyed = true;
      compass?.unmount();
    };
  });
</script>

<div class="shell">
  <header class="bar">
    <h1>MongoDB Compass Online</h1>
    <p class="limited" data-testid="compass-limited">
      <strong>Limited version.</strong>
      {#if bundle === false}
        The Compass interface is not built into this deployment; this page only checks the sandbox proxy.
      {:else}
        A throwaway sandbox database with the playground's limits. Nothing is saved or shareable: a refresh keeps your sandbox, but closing the tab or pressing Reset deletes it.
      {/if}
    </p>
  </header>

  <div class="toolbar">
    <button
      class="notes-toggle"
      type="button"
      aria-expanded={notesOpen}
      aria-controls="compass-notes"
      onclick={() => {
        notesOpen = !notesOpen;
        if (notesOpen) onEvent('compass_notes');
      }}
    >
      {notesOpen ? '▾' : '▸'} What is available, limits and how it works
    </button>
    {#if downloadUrl}
      <a class="download" href={downloadUrl} target="_blank" rel="noopener" data-testid="compass-download" onclick={() => onEvent('compass_download')}>
        Get the free desktop app ↗
      </a>
    {/if}
    {#if compass || timing}
    <div class="timer" class:warn={!over && (left < 120000 || idleLeft < 60000)} class:over data-testid="compass-timer" aria-live="polite" title="A session ends after 30 minutes, or after 5 minutes without a command. Its data is deleted when it ends.">
      {#if !timing}
        Connecting to the sandbox…
      {:else if over}
        Session ended ({why === 'idle' ? 'idle for 5 minutes' : why === 'closed' ? 'connection closed' : '30 minute limit'}): reset to start a new one
      {:else}
        Ends in <strong>{clock(left)}</strong> · idle limit <strong>{clock(idleLeft)}</strong>
      {/if}
    </div>
    {/if}
    {#if !(bundle && !wanted && !compass)}
    <button class="reset" type="button" onclick={reset} data-testid="compass-reset" title="Delete everything in the sandbox and start again">
      Reset sandbox
    </button>
    {/if}
  </div>

  <div class="about">
    <div class="about-body" id="compass-notes" hidden={!notesOpen}>
      <p>
        MongoDB Compass, the GUI for MongoDB, in your browser, running against the same throwaway sandbox as the playground.
        Use <strong>Reset sandbox</strong> to delete everything you created and start again.
      </p>
      {#if downloadUrl}
        <p>
          For the full experience, with your own databases and every feature,
          <a href={downloadUrl} target="_blank" rel="noopener" onclick={() => onEvent('compass_download')}>download the free MongoDB Compass desktop app ↗</a>.
        </p>
      {/if}

      <h2>What you can do</h2>
      <ul>
        <li>Browse, filter, insert, edit and delete documents in the <strong>Documents</strong> tab.</li>
        <li>Build and run pipelines in the <strong>Aggregations</strong> tab.</li>
        <li>Create and drop indexes in the <strong>Indexes</strong> tab, and use <strong>Explain Plan</strong> from the query bars.</li>
        <li>Create collections in the one database, <code>playground</code>.</li>
      </ul>

      <h2>Limits</h2>
      <ul>
        {#if limits}
          <li>{limits.maxCollections} collections, {limits.maxDocsPerCollection} documents in each</li>
          <li>{limits.maxIndexesPerCollection} indexes per collection besides <code>_id</code>, {limits.maxTimeMs / 1000} s per operation</li>
        {:else}
          <li>The limits listed at <a href="/api/v1/limits">/api/v1/limits</a></li>
        {/if}
        <li>Replies up to 48 MB, 600 commands per minute</li>
        <li>
          A session lasts at most <strong>30 minutes</strong>, and ends after <strong>5 minutes without a command</strong> (Compass's
          background heartbeats do not count). The countdown is shown above, and a page refresh keeps the session and its clock. Its data is
          deleted when it ends.
        </li>
        <li>Everything is public and ephemeral: do not put secrets or personal data in it</li>
      </ul>

      <h2>Not available here</h2>
      <ul>
        <li>
          <strong>Saving and sharing.</strong> A sandbox session cannot be saved or shared: there are no share links, and Compass's
          saved queries and saved aggregations are turned off. A page refresh keeps your sandbox (Compass reconnects and reopens where you were), but
          everything is deleted when the session ends, when you press Reset, or about two minutes after you close the tab, and it is
          not carried over to the MongoDB Playground. To keep or share work, use the
          <a href="/">MongoDB Playground</a> directly: Share gives a link and Export gives a mongosh script.
        </li>
        <li>
          <strong>Atlas Search and Vector Search</strong> (search indexes, <code>$search</code>, <code>$vectorSearch</code>): not available in this
          online version. Try them in the <a href="/">MongoDB Playground</a> directly.
        </li>
        <li>The Schema, Validation and Global Writes tabs, the embedded shell, import and export, and the AI features</li>
        <li>Other connections or databases: there is one fixed connection and one database</li>
        <li><code>$where</code>, <code>$function</code>, <code>$out</code>, <code>$merge</code>, admin commands, cross-database references and transactions</li>
        <li>Views, capped and time-series collections, change streams, and storage statistics (shown as N/A)</li>
      </ul>

      <h2>Usage counts</h2>
      <p>
        Anonymous counts are kept to see how this is used: how long a session lasted, how many commands it ran, why it ended and
        how many were refused (by kind), plus page views, resets and clicks on the notes and the desktop app link. Never your
        documents, queries or connection details.
      </p>

      <h2>How the connection works</h2>
      <p>
        Your browser talks to a filtering proxy on this server, never to MongoDB. The proxy checks every command against the
        limits above and runs it on a throwaway database. The real MongoDB connection string stays on the server and is never
        sent to your browser: the connection you see in Compass is a placeholder.
      </p>
      <p data-testid="compass-proxy" class:ok={status} class:bad={failure}>
        {#if status}
          Proxy check: connected. It speaks the MongoDB wire protocol (version {status.wireVersion}), answered a ping, and the
          sandbox database has {status.collections} collections. A command that is not allowed was refused:
          <em>{status.refused}</em>
        {:else if failure}
          Proxy check: could not reach the proxy: {failure}.
        {:else}
          Proxy check: checking…
        {/if}
      </p>
    </div>
  </div>

  {#if bundle && (wanted || compass)}
    <div class="compass" data-testid="compass-ui">
      <div class="mount" bind:this={host}></div>
    </div>
    {#if compassError}
      <p class="bad">Compass could not start: {compassError}.</p>
    {/if}
  {:else if bundle}
    <div class="compass empty narrow" data-testid="compass-narrow">
      <p>
        <strong>MongoDB Compass needs a wider screen.</strong> On a phone, use the <a href="/">MongoDB Playground</a>, or open this
        page on a laptop.
      </p>
      <button class="tryit" type="button" onclick={() => (tryAnyway = true)}>Try Compass here anyway</button>
    </div>
  {:else if bundle === false}
    <div class="compass empty"><p>The Compass interface is not built into this deployment.</p></div>
  {/if}

  <p class="licence">
    The MongoDB Compass Online code (this page and its server-side proxy) is licensed under the SSPL v1; Compass is © MongoDB, Inc.
    The rest of MongoDB Playground is Apache-2.0. See
    <a href="https://github.com/desteves/mongodb-playground/blob/main/THIRD_PARTY_LICENSES.md" target="_blank" rel="noopener">third-party licences</a>.
  </p>
</div>

<style>
  /* One scroll only: the page fills the content area and does not scroll; Compass scrolls its own panels. */
  .shell {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem 1rem 0.5rem;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 1rem;
  }
  h1 {
    margin: 0;
    font-size: 1.35rem;
  }
  h2 {
    margin: 0.75rem 0 0.25rem;
    font-size: 1rem;
  }
  .limited {
    margin: 0;
    font-size: 0.9rem;
    color: var(--muted, #64748b);
  }
  .limited strong {
    color: var(--text, inherit);
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: stretch;
    gap: 0.5rem 0.75rem;
  }
  .toolbar > * {
    display: inline-flex;
    align-items: center;
  }
  .toolbar > .timer {
    display: block;
    align-self: center;
    white-space: nowrap;
  }
  /* the notes are easy to miss, so the toggle is bold, coloured and boxed like a button */
  .notes-toggle {
    font: inherit;
    font-size: 0.9rem;
    font-weight: 700;
    cursor: pointer;
    color: var(--accent, #00684a);
    border: 1px solid var(--accent, #00684a);
    background: color-mix(in srgb, var(--accent, #00684a) 10%, transparent);
    border-radius: 8px;
    padding: 0.3rem 0.75rem;
  }
  .notes-toggle:hover {
    background: color-mix(in srgb, var(--accent, #00684a) 18%, transparent);
  }
  .download {
    font-size: 0.85rem;
    font-weight: 600;
    padding: 0.3rem 0.8rem;
    border-radius: 8px;
    border: 1px solid var(--accent, #00684a);
    color: var(--accent, #00684a);
    text-decoration: none;
  }
  .download:hover {
    background: color-mix(in srgb, var(--accent, #00684a) 10%, transparent);
  }
  .timer {
    font-size: 0.9rem;
    padding: 0.25rem 0.7rem;
    border: 1px solid var(--border, #cbd5e1);
    border-radius: 8px;
    color: var(--text, inherit);
  }
  .timer.warn {
    color: #b45309;
  }
  :global([data-theme='dark']) .timer.warn {
    color: #fbbf24;
  }
  .timer.over {
    color: var(--danger, #b91c1c);
    font-weight: 600;
  }
  :global([data-theme='dark']) .timer.over {
    color: #f87171;
  }
  .reset {
    --reset: var(--danger, #b91c1c);
    margin-left: auto;
    font: inherit;
    font-size: 0.85rem;
    padding: 0.3rem 0.8rem;
    border-radius: 8px;
    border: 1px solid var(--reset);
    background: transparent;
    color: var(--reset);
    cursor: pointer;
  }
  :global([data-theme='dark']) .reset {
    --reset: #f87171;
  }
  .reset:hover {
    background: color-mix(in srgb, var(--reset) 12%, transparent);
  }
  .about-body {
    max-height: 40vh;
    overflow: auto;
    padding: 0 0.25rem 0.5rem;
    font-size: 0.9rem;
  }
  .about-body p,
  .about-body ul {
    margin: 0.25rem 0;
  }
  .compass {
    position: relative;
    flex: 1;
    min-height: 320px;
    border: 1px solid var(--border, #cbd5e1);
    border-radius: 8px;
    overflow: hidden;
  }
  .compass.empty {
    display: grid;
    place-items: center;
    color: var(--muted, #64748b);
  }
  .compass.narrow {
    flex: none;
    min-height: 0;
    padding: 1rem;
    gap: 0.75rem;
    text-align: center;
  }
  .compass.narrow p {
    margin: 0;
  }
  .tryit {
    font: inherit;
    font-size: 0.85rem;
    padding: 0.3rem 0.8rem;
    border-radius: 8px;
    border: 1px solid var(--border, #cbd5e1);
    background: transparent;
    color: inherit;
    cursor: pointer;
  }
  .mount {
    position: absolute;
    inset: 0;
  }
  .licence {
    margin: 0;
    font-size: 0.75rem;
    color: var(--muted, #64748b);
  }
  .bad {
    color: var(--danger, #b91c1c);
  }
</style>
