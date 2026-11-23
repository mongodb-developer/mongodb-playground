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

<div class="page">
  <h1>Compass Online</h1>

  <div class="wip" role="alert">
    <strong>Work in progress.</strong>
    {#if bundle === false}
      The Compass interface is not built into this deployment. This page only checks the connection to the sandbox proxy.
    {:else}
      Compass runs against a throwaway sandbox database with the playground's limits, and what it does may change.
    {/if}
  </div>

  <p class="lead">
    MongoDB Compass, the GUI for MongoDB, in your browser, running against the same throwaway sandbox as the playground.
  </p>

  {#if bundle}
    <div class="compass" bind:this={host} data-testid="compass-ui"></div>
    {#if compassError}
      <p class="bad">Compass could not start: {compassError}.</p>
    {/if}
  {/if}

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

  <h2>What will apply</h2>
  <p>Compass will run under every limit the playground has today, enforced on the server:</p>
  <ul>
    {#if limits}
      <li>{limits.maxCollections} collections, {limits.maxDocsPerCollection} documents each</li>
      <li>
        {limits.maxTimeMs / 1000} s per operation, {limits.maxIndexesPerCollection} indexes per collection
      </li>
    {:else}
      <li>The limits listed at <a href="/api/v1/limits">/api/v1/limits</a></li>
    {/if}
    <li>No server-side JavaScript (<code>$where</code>, <code>$function</code>), no <code>$out</code> or <code>$merge</code>, no admin commands, no other databases</li>
    <li>Your data lives in a throwaway database that is dropped when the session ends (after at most 8 minutes)</li>
    <li>The MongoDB connection string stays on the server and is never sent to your browser</li>
  </ul>

  <h2>Licence</h2>
  <p>
    The Compass Online code (this page and its server-side proxy) is licensed under the SSPL v1; Compass is © MongoDB, Inc.
    The rest of MongoDB Playground is Apache-2.0. See
    <a href="https://github.com/desteves/mongodb-playground/blob/main/THIRD_PARTY_LICENSES.md" target="_blank" rel="noopener">third-party licences</a>.
  </p>
</div>

<style>
  .wip {
    border: 1px solid var(--warn, #b45309);
    background: color-mix(in srgb, var(--warn, #f59e0b) 14%, transparent);
    border-radius: 8px;
    padding: 0.75rem 1rem;
    margin: 0 0 1rem;
  }
  .compass {
    height: 75vh;
    min-height: 520px;
    margin: 0 0 1.5rem;
    border: 1px solid var(--border, #cbd5e1);
    border-radius: 8px;
    overflow: hidden;
  }
  .bad {
    color: var(--danger, #b91c1c);
  }
</style>
