<script lang="ts">
  import { onMount } from 'svelte';
  import { site } from '../lib/site.svelte';
  import { isDark } from '../lib/ui.svelte';

  let host: HTMLElement;

  // The Compass island (SSPL-1.0) is a separate lazy chunk and is only fetched on this page. It is a stub for now.
  onMount(() => {
    let unmount = () => {};
    let gone = false;
    import('../../compass-island').then((m) => {
      if (!gone) unmount = m.mount(host, { darkMode: isDark() });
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
    <strong>Work in progress.</strong> This page is a placeholder. It does not connect to any database yet, and what it will do may change.
  </div>

  <p class="lead">
    MongoDB Compass, the GUI for MongoDB, in your browser, running against the same throwaway sandbox as the playground.
  </p>

  <div bind:this={host} class="island" data-testid="compass-island"></div>

  <h2>What will apply</h2>
  <p>Compass will run under every limit the playground has today, enforced on the server:</p>
  <ul>
    {#if site.limits}
      <li>{site.limits.maxCollections} collections, {site.limits.maxDocsPerCollection} documents each</li>
      <li>{site.limits.maxTimeMs / 1000} s per operation, {site.limits.maxIndexesPerCollection} indexes, 1 Atlas Search and 1 Vector Search index per collection</li>
    {:else}
      <li>The limits listed at <a href="/api/v1/limits">/api/v1/limits</a></li>
    {/if}
    <li>No server-side JavaScript (<code>$where</code>, <code>$function</code>), no <code>$out</code> or <code>$merge</code>, no admin commands, no other databases</li>
    <li>Your data lives in a throwaway database that is dropped when the session ends</li>
    <li>The MongoDB connection string stays on the server and is never sent to your browser</li>
  </ul>

  <h2>Licence</h2>
  <p>
    Compass is © MongoDB, Inc. and licensed under the SSPL v1. The rest of MongoDB Playground is Apache-2.0.
    See <a href="https://github.com/desteves/mongodb-playground/blob/main/THIRD_PARTY_LICENSES.md" target="_blank" rel="noopener">third-party licences</a>.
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
  .island:empty {
    display: none;
  }
</style>
