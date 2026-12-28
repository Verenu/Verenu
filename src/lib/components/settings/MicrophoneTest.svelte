<script lang="ts">
  import { onDestroy } from 'svelte';
  import { formatIpcError } from '../../errors';
  import { createListenerScope } from '../../listenerScope';
  import { invoke, listen } from '../../tauri';
  import Icon from '../Icon.svelte';
  import { testVerdict } from './microphones';

  /** Shows the voice as it comes in, so choosing a microphone and setting its gain has something to go by. */
  let { gain, device }: { gain: number; device: string } = $props();

  const BARS = 56;
  let phase = $state<'idle' | 'starting' | 'listening'>('idle');
  let message = $state('');
  let failed = $state(false);
  let strip = $state<HTMLElement | null>(null);
  /** The level arrives with the gain the test started at. The slider moves the bars at once. */
  let startGain = 1;
  let peak = 0;
  let next = 0;
  const listeners = createListenerScope();

  // Straight to the elements: 20 levels a second should not run the page's rendering.
  function draw(level: number) {
    if (phase !== 'listening' || !strip) return;
    const loud = Math.min(1, (level * gain) / startGain);
    peak = Math.max(peak, loud);
    const bars = strip.children as HTMLCollectionOf<HTMLElement>;
    bars[next].style.transform = `scaleY(${Math.max(0.06, Math.min(1, Math.sqrt(loud) * 1.15))})`;
    bars[next].dataset.at = 'now';
    bars[(next + BARS - 1) % BARS].dataset.at = 'said';
    for (let gap = 1; gap <= 5; gap++) {
      const ahead = bars[(next + gap) % BARS];
      ahead.style.transform = '';
      delete ahead.dataset.at;
    }
    next = (next + 1) % BARS;
  }

  function finish(error: string | null = null) {
    if (phase === 'idle') return;
    const heard = phase === 'listening';
    phase = 'idle';
    failed = error !== null;
    message = error ?? (heard ? testVerdict(peak) : '');
    for (const bar of strip?.children ?? []) {
      (bar as HTMLElement).style.transform = '';
      delete (bar as HTMLElement).dataset.at;
    }
  }

  async function start() {
    phase = 'starting';
    message = '';
    failed = false;
    [peak, next, startGain] = [0, 0, gain];
    try {
      await invoke('start_microphone_test');
      if (phase === 'starting') phase = 'listening';
      else void invoke('stop_microphone_test');
    } catch (err) {
      finish(formatIpcError(err, 'Could not open this microphone'));
    }
  }

  function stop() {
    if (phase === 'idle') return;
    finish();
    void invoke('stop_microphone_test').catch(() => {});
  }

  // Another microphone means another test.
  let tested = '';
  $effect(() => {
    if (device === tested) return;
    tested = device;
    message = '';
    if (phase !== 'idle') stop();
  });

  listeners.track(listen<number>('verenu:microphone-test-level', (event) => draw(event.payload)));
  listeners.track(listen<boolean>('verenu:microphone-test-ended', (event) => finish(event.payload ? 'The microphone stopped responding.' : null)));
  onDestroy(() => { stop(); listeners.dispose(); });
</script>

<svelte:window onblur={stop} />

<div class="mic-test" class:live={phase === 'listening'}>
  <button type="button" class="btn-ghost btn-compact" aria-pressed={phase !== 'idle'} onclick={() => (phase === 'idle' ? void start() : stop())}>
    <Icon name={phase === 'idle' ? 'mic' : 'stop'} size={14} />{phase === 'idle' ? 'Test' : 'Stop'}
  </button>
  <div class="strip" class:quiet={phase !== 'listening' && Boolean(message)} bind:this={strip} aria-hidden="true">{#each { length: BARS } as _, index (index)}<i></i>{/each}</div>
  <p class="said" class:failed class:sr-only={phase === 'listening'} role="status">{phase === 'listening' ? 'Say something.' : message}</p>
</div>

<style>
  .mic-test { display: grid; grid-template-columns: 76px minmax(0, 1fr); align-items: center; gap: 0 var(--s-4); width: 100%; }
  .mic-test .btn-ghost { justify-content: center; }
  .strip { grid-area: 1 / 2; display: flex; align-items: center; justify-content: space-between; height: 40px; min-width: 0; }
  .strip i { flex: 0 0 3px; height: 100%; border-radius: 2px; background: var(--line-strong); transform: scaleY(0.08); transition: transform 90ms linear; }
  .live .strip :global(i[data-at='said']) { background: var(--voice); }
  .live .strip :global(i[data-at='now']) { background: var(--ink); }
  /* The result takes the place of the resting strip, so the row keeps one height. */
  .strip.quiet { visibility: hidden; }
  .said { grid-area: 1 / 2; margin: 0; pointer-events: none; color: var(--ink-mute); font-size: var(--fs-small); line-height: 18px; }
  .said.failed { color: var(--danger); }
  /* The strip falls back to rest when a test ends, from the first bar to the last. */
  .mic-test:not(.live) .strip i { transition: transform var(--ui-duration-panel) var(--ui-ease-out); }
</style>
