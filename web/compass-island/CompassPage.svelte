<!-- SPDX-License-Identifier: SSPL-1.0 -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { checkProxy, type ProxyStatus } from './proxy';
  import type { IslandLimits } from './index';

  let { limits = null }: { limits?: IslandLimits | null } = $props();

  let status = $state<ProxyStatus | null>(null);
  let failure = $state('');

  onMount(() => {
    checkProxy().then(
      (s) => (status = s),
      (e) => (failure = e instanceof Error ? e.message : String(e)),
    );
  });
</script>

<div class="page">
  <h1>Compass Online</h1>

  <div class="wip" role="alert">
    <strong>Work in progress.</strong> The Compass interface is not here yet. This page only checks the connection to the
    sandbox proxy, and what it will do may change.
  </div>

  <p class="lead">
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
  .bad {
    color: var(--danger, #b91c1c);
  }
</style>
