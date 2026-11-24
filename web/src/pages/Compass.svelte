<script lang="ts">
  import { onMount } from 'svelte';
  import { site } from '../lib/site.svelte';
  import { isDark } from '../lib/ui.svelte';

  // The whole page lives in the Compass island (SSPL-1.0), a separate lazy chunk fetched only here. This file is just
  // the host: it must stay free of Compass code (scripts/check-compass-isolation.sh).
  let host: HTMLElement;

  onMount(() => {
    let unmount = () => {};
    let gone = false;
    import('../../compass-island').then((m) => {
      if (!gone) unmount = m.mount(host, { limits: site.limits, darkMode: isDark() });
    });
    return () => {
      gone = true;
      unmount();
    };
  });
</script>

<div class="host" bind:this={host}></div>

<style>
  /* fills the content area (see App.svelte: the page does not scroll, Compass scrolls its own panels) */
  .host {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
</style>
