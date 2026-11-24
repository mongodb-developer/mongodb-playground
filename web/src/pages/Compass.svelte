<script lang="ts">
  import { onMount } from 'svelte';
  import { sendEvent } from '../lib/api';
  import { mongodbUrl, site } from '../lib/site.svelte';
  import { isDark } from '../lib/ui.svelte';

  // The whole page lives in the Compass island (SSPL-1.0), a separate lazy chunk fetched only here. This file is just
  // the host: it must stay free of Compass code (scripts/check-compass-isolation.sh).
  let host: HTMLElement;
  let handle = $state<{ setDarkMode(dark: boolean): void; unmount(): void } | null>(null);

  onMount(() => {
    let gone = false;
    import('../../compass-island').then((m) => {
      if (gone) return;
      handle = m.mount(host, {
        limits: site.limits,
        darkMode: isDark(),
        // anonymous usage counts through the app's own event endpoint (type and a short label only)
        onEvent: (type, extra) => sendEvent(type, extra),
        // the free desktop app, with the project's UTM parameters (the island must not build mongodb.com links itself)
        downloadUrl: mongodbUrl('https://www.mongodb.com/try/download/compass'),
      });
    });
    return () => {
      gone = true;
      handle?.unmount();
    };
  });

  // the site's Light/Dark toggle also switches Compass
  $effect(() => {
    handle?.setDarkMode(isDark());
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
