<script lang="ts">
  import { onMount } from 'svelte';
  import { isAndroid } from '../../platform';
  import { hotkeyLabels } from '../../hotkey.svelte';
  import LogoMark from '../../components/layout/LogoMark.svelte';
  import ShortcutRecovery from '../../components/ShortcutRecovery.svelte';
  import { desktopShortcut } from '../../shortcutStatus.svelte';

  let { onDeviceSizeMb = null }: { onDeviceSizeMb?: number | null } = $props();

  const keyLabels = $derived(hotkeyLabels());
  const shortcutUnavailable = $derived(!isAndroid && desktopShortcut('dictation')?.active === null);

  let introReady = $state(false);
  onMount(() => {
    const t = setTimeout(() => { introReady = true; }, 60);
    return () => clearTimeout(t);
  });
</script>

<div class="step intro-step">
  <div class="intro-brand" class:ready={introReady}>
    <div class="intro-lockup">
      <div class="intro-mark">
        <LogoMark />
      </div>
      <div class="intro-wordmark">
        <h1 class="brand-name">Verenu</h1>
        <p class="brand-tagline">Talk instead of typing</p>
      </div>
    </div>
  </div>

  <div class="how-it-works" class:ready={introReady}>
    <p class="how-line">
      {#if isAndroid}
        Tap the pill above your keyboard, talk, then tap Stop.
      {:else if shortcutUnavailable}
        Hold a shortcut, talk, let go.
      {:else}
        Hold {#each keyLabels as k, i}{#if i > 0}<span class="how-plus">+</span>{/if}<kbd>{k}</kbd>{/each}, talk, let go.
      {/if}
      <span class="how-result">Your words appear wherever you were typing.</span>
    </p>
    <div class="how-needs">
      <p class="how-label">You need</p>
      <ul>
        <li>A microphone</li>
        <li>A free API key, or a {onDeviceSizeMb ? `${onDeviceSizeMb} MB ` : ''}model that runs on this {isAndroid ? 'phone' : 'computer'}</li>
      </ul>
    </div>
  </div>

  <ShortcutRecovery />
  {#if !shortcutUnavailable}<p class="intro-note" class:ready={introReady}>Setup takes about 2 minutes</p>{/if}
</div>

<style>
  .intro-step {
    align-items: center;
    text-align: center;
    max-width: 500px;
    gap: 22px;
  }

  .intro-brand {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    opacity: 0;
    transform: translateY(14px);
    transition: opacity 0.5s ease, transform 0.5s ease;
  }

  .intro-brand.ready { opacity: 1; transform: none; }

  .intro-lockup { display: flex; align-items: center; gap: 16px; }

  .intro-mark {
    width: 48px;
    height: 40px;
    flex-shrink: 0;
    color: var(--accent);
  }

  .intro-mark :global(svg) { display: block; }

  .intro-wordmark { display: flex; flex-direction: column; gap: 2px; text-align: left; }

  .brand-name {
    font-family: var(--serif);
    font-size: 28px;
    font-weight: 500;
    color: var(--ink-strong);
    margin: 0;
    letter-spacing: -0.3px;
    line-height: 1.1;
  }

  .brand-tagline { font-size: 13px; color: var(--ink-mute); margin: 0; line-height: 1.3; }

  .how-it-works {
    background: var(--paper-2);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
    padding: 18px 22px;
    text-align: left;
    opacity: 0;
    transform: translateY(10px);
    transition: opacity 0.5s 0.15s ease, transform 0.5s 0.15s ease;
  }

  .how-it-works.ready { opacity: 1; transform: none; }

  .how-line {
    margin: 0;
    font-size: 15px;
    line-height: 1.7;
    color: var(--ink-strong);
  }

  .how-plus { color: var(--ink-faint); padding: 0 4px; }
  .how-result { display: block; color: var(--ink-mute); font-size: 13.5px; }

  .how-needs { margin-top: 14px; padding-top: 14px; border-top: 1px solid var(--line); }

  .how-label { margin: 0 0 6px; font-size: 12px; font-weight: 500; color: var(--ink-faint); }

  .how-needs ul { margin: 0; padding-left: 18px; display: grid; gap: 4px; }
  .how-needs li { font-size: 13px; line-height: 1.5; color: var(--ink-soft); }
  .how-needs li::marker { color: var(--accent); }

  .intro-note {
    font-size: 12px;
    color: var(--ink-faint);
    margin: 0;
    opacity: 0;
    transform: translateY(8px);
    transition: opacity 0.5s 0.28s ease, transform 0.5s 0.28s ease;
  }

  .intro-note.ready { opacity: 1; transform: none; }

  @media (prefers-reduced-motion: reduce) {
    .intro-brand, .how-it-works, .intro-note {
      opacity: 1;
      transform: none;
      transition: none;
    }
  }

  @media (max-height: 660px) {
    .intro-step { gap: 14px; }
    .how-it-works { padding: 14px 18px; }
    .how-needs { margin-top: 10px; padding-top: 10px; }
  }
</style>
