<script lang="ts">
  import { onMount } from 'svelte';
  import { emit, invoke } from '../../tauri';
  import { formatIpcError } from '../../errors';
  import { formatLocal } from '../../localTime.svelte';
  import { icons } from '../../icons';
  import Callout from '../../components/Callout.svelte';

  let until = $state(0);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let version = 0;

  const icon = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${icons.eyeOff}</svg>`;
  const back = $derived(formatLocal(until, { hour: 'numeric', minute: '2-digit' }));

  async function refresh() {
    const started = ++version;
    try {
      const left = Number(await invoke<number>('android_pill_hidden_ms')) || 0;
      if (started !== version) return;
      clearTimeout(timer);
      until = left > 0 ? Date.now() + left : 0;
      if (left > 0) timer = setTimeout(() => { until = 0; }, left);
    } catch (err) {
      console.error('android_pill_hidden_ms failed:', err);
    }
  }

  async function show() {
    try {
      await invoke('android_show_pill');
      version++;
      clearTimeout(timer);
      until = 0;
    } catch (err) {
      void emit('verenu:error', formatIpcError(err, 'Could not show the pill'));
    }
  }

  onMount(() => {
    const onVisible = () => { if (document.visibilityState === 'visible') void refresh(); };
    void refresh();
    document.addEventListener('visibilitychange', onVisible);
    // The pill can also be hidden while typing in Verenu itself.
    window.addEventListener('verenu-ime', refresh);
    return () => {
      version++;
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisible);
      window.removeEventListener('verenu-ime', refresh);
    };
  });
</script>

{#if until}
  <Callout severity="info" iconHtml={icon} title="The dictation pill is hidden" action={{ label: 'Show pill', onclick: show }}>
    It comes back at {back}.
  </Callout>
{/if}
