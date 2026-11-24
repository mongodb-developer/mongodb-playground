<!-- SPDX-License-Identifier: SSPL-1.0 -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { bundleAvailable, mountCompass } from './compass';
  import { checkProxy, type ProxyStatus } from './proxy';
  import type { IslandLimits } from './index';

  let { limits = null, darkMode = false }: { limits?: IslandLimits | null; darkMode?: boolean } = $props();

  let status = $state<ProxyStatus | null>(null);
  let failure = $state('');
  /** null while checking, then whether this deployment serves the Compass bundle. */
  let bundle = $state<boolean | null>(null);
  let compassError = $state('');
  let host = $state<HTMLElement>();

  onMount(() => {
    let unmount = () => {};
    let gone = false;
    checkProxy().then(
      (s) => (status = s),
      (e) => (failure = e instanceof Error ? e.message : String(e)),
    );
    bundleAvailable().then(async (has) => {
      bundle = has;
      if (!has) return;
      // wait for the container to exist
      await Promise.resolve();
      if (gone || !host) return;
      try {
        const un = await mountCompass(host, darkMode);
        if (gone) un();
        else unmount = un;
      } catch (e) {
        compassError = e instanceof Error ? e.message : String(e);
      }
    });
    return () => {
      gone = true;
      unmount();
    };
  });
</script>

<div class="shell">
  <header class="bar">
    <h1>MongoDB Compass Online</h1>
    <div class="wip" role="alert">
      <strong>Work in progress.</strong>
      {#if bundle === false}
        The Compass interface is not built into this deployment; this page only checks the sandbox proxy.
      {:else}
        A throwaway sandbox database with the playground's limits. What it does may change.
      {/if}
    </div>
  </header>

  <details class="about">
    <summary>Limits, sandbox proxy and licence</summary>
    <div class="about-body">
      <p>
        MongoDB Compass, the GUI for MongoDB, in your browser, running against the same throwaway sandbox as the playground.
      </p>
      <h2>Sandbox proxy</h2>
      <p data-testid="compass-proxy" class:ok={status} class:bad={failure}>
        {#if status}
          Connected. The proxy speaks the MongoDB wire protocol (version {status.wireVersion}), answered a ping, and the
          sandbox database has {status.collections} collections. A command that is not allowed was refused:
          <em>{status.refused}</em>
        {:else if failure}
          Could not reach the proxy: {failure}.
        {:else}
          Checking the proxy…
        {/if}
      </p>
      <h2>What applies</h2>
      <ul>
        {#if limits}
          <li>{limits.maxCollections} collections, {limits.maxDocsPerCollection} documents each</li>
          <li>{limits.maxTimeMs / 1000} s per operation, {limits.maxIndexesPerCollection} indexes per collection</li>
        {:else}
          <li>The limits listed at <a href="/api/v1/limits">/api/v1/limits</a></li>
        {/if}
        <li>No server-side JavaScript (<code>$where</code>, <code>$function</code>), no <code>$out</code> or <code>$merge</code>, no admin commands, no other databases</li>
        <li>Your data lives in a throwaway database that is dropped when the session ends (after at most 8 minutes)</li>
        <li>The MongoDB connection string stays on the server and is never sent to your browser</li>
      </ul>
    </div>
  </details>

  {#if bundle}
    <div class="compass" data-testid="compass-ui">
      <div class="mount" bind:this={host}></div>
    </div>
    {#if compassError}
      <p class="bad">Compass could not start: {compassError}.</p>
    {/if}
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
  .wip {
    border: 1px solid var(--warn, #b45309);
    background: color-mix(in srgb, var(--warn, #f59e0b) 14%, transparent);
    border-radius: 8px;
    padding: 0.3rem 0.7rem;
    font-size: 0.85rem;
  }
  .about summary {
    cursor: pointer;
    font-size: 0.85rem;
    color: var(--muted, #64748b);
  }
  .about-body {
    max-height: 35vh;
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
