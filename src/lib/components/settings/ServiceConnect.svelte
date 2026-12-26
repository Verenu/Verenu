<script lang="ts">
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { MOTION_MS, motionMs, reducedMotionEnabled } from '../../motion';
  import Callout from '../Callout.svelte';
  import Icon from '../Icon.svelte';
  import type { BuiltinProvider } from './builtinProviders';
  import { API_KEY_EXPLAINED, PROVIDER_FACTS } from './providerFacts';
  import { saveProviderKey } from './providerKeys';

  /** Connects an account in three steps: open the site, make a key, paste it. Also replaces a key that stopped working. */
  let {
    provider,
    replacing = false,
    submitLabel = 'Save key',
    useAfterSaving = false,
    autofocus = false,
    onsaved,
    oncancel,
  }: {
    provider: BuiltinProvider;
    replacing?: boolean;
    submitLabel?: string;
    /** What the button promised when it was pressed. Saving changes the page, so it cannot be worked out afterwards. */
    useAfterSaving?: boolean;
    autofocus?: boolean;
    onsaved: (notice: string, use: boolean) => void;
    oncancel?: () => void;
  } = $props();

  const facts = $derived(PROVIDER_FACTS[provider.id]);
  let key = $state('');
  let error = $state('');
  let busy = $state(false);
  let shown = $state(false);
  let input = $state<HTMLInputElement | null>(null);

  async function openSite() {
    try {
      const { open } = await import('@tauri-apps/plugin-shell');
      await open(provider.keyUrl);
    } catch {
      window.open(provider.keyUrl, '_blank', 'noopener');
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !key.trim()) return;
    busy = true;
    error = '';
    const use = useAfterSaving;
    const result = await saveProviderKey(provider.id, key);
    busy = false;
    if (result.error) { error = result.error; input?.focus({ preventScroll: true }); return; }
    key = '';
    onsaved(result.notice ?? '', use);
  }

  function focusWhenAsked(node: HTMLInputElement) {
    if (!autofocus) return;
    requestAnimationFrame(() => node.focus({ preventScroll: true }));
    // Bring the steps and the field into view once the row has finished opening.
    const timer = setTimeout(() => node.form?.scrollIntoView({ block: 'nearest', behavior: reducedMotionEnabled() ? 'auto' : 'smooth' }), motionMs(MOTION_MS.base) + 40);
    return { destroy: () => clearTimeout(timer) };
  }
</script>

<form class="connect" aria-label="Provider key form" onsubmit={submit}>
  <ol class="steps">
    {#each facts.steps as step, index (step)}
      <li>
        <div>
          {#if index === 0}<button type="button" class="ui-link site" onclick={openSite}>Open {facts.site}<Icon name="external" size={13} /></button>{/if}
          <span>{step}</span>
        </div>
      </li>
    {/each}
  </ol>
  <label class="key-label" for="service-key-{provider.id}">{replacing ? `Paste your new ${provider.label} key` : `Paste your ${provider.label} key here`}</label>
  <div class="key-line">
    <div class="key-field">
    <input
      bind:this={input}
      id="service-key-{provider.id}"
      class="key-input"
      type={shown ? 'text' : 'password'}
      bind:value={key}
      use:focusWhenAsked
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      placeholder={provider.placeholder}
      readonly={busy}
      aria-label={`${provider.label} API key`}
      aria-invalid={error ? 'true' : undefined}
      aria-describedby="service-key-{provider.id}-note"
    />
    <button type="button" class="icon-btn reveal" aria-label={shown ? 'Hide the key' : 'Show the key'} aria-pressed={shown} onclick={() => (shown = !shown)}><Icon name={shown ? 'eyeOff' : 'eye'} size={15} /></button>
    </div>
    <button type="submit" class="btn-primary" disabled={busy || !key.trim()}>{busy ? 'Checking…' : submitLabel}</button>
    {#if oncancel}<button type="button" class="btn-ghost" disabled={busy} onclick={oncancel}>Cancel</button>{/if}
  </div>
  {#if error}
    <div transition:slide={{ duration: motionMs(MOTION_MS.fast), easing: cubicOut }}><Callout severity="error" compact>{error}</Callout></div>
  {/if}
  <p id="service-key-{provider.id}-note" class="key-note">{API_KEY_EXPLAINED} It is kept in this device's secure storage and never shown again.</p>
</form>

<style>
  .connect { display: grid; gap: var(--s-2); scroll-margin-bottom: 36px; }
  .steps { list-style: none; counter-reset: step; display: grid; gap: 6px; margin: 0 0 var(--s-2); padding: 0; color: var(--ink-soft); font-size: var(--fs-body); line-height: 1.45; }
  .steps li { counter-increment: step; display: grid; grid-template-columns: 14px minmax(0, 1fr); align-items: baseline; column-gap: 8px; }
  .steps li::before { content: counter(step); color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .steps div { display: flex; flex-wrap: wrap; align-items: baseline; gap: 2px 8px; }
  .site { display: inline-flex; align-items: center; gap: 5px; }
  .key-label { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .key-line { display: flex; flex-wrap: wrap; gap: var(--s-2); }
  .key-field { position: relative; flex: 1 1 200px; min-width: 0; }
  .reveal { position: absolute; top: 4px; right: 4px; width: 28px; height: 28px; }
  .key-input { width: 100%; height: 36px; box-sizing: border-box; padding: 0 38px 0 12px; border: 1px solid var(--line-strong); border-radius: var(--r-sm); background: var(--card); color: var(--ink); font: inherit; font-size: var(--fs-body); }
  .key-input:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  .key-input[aria-invalid] { border-color: var(--danger); }
  .key-note { margin: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; text-wrap: pretty; }
</style>
