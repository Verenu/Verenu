<script lang="ts">
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { MOTION_MS, motionMs, reducedMotionEnabled } from '../../motion';
  import Callout from '../Callout.svelte';
  import type { BuiltinProvider } from './builtinProviders';
  import KeyField from './KeyField.svelte';
  import KeySteps from './KeySteps.svelte';
  import { KEY_NOTE, PROVIDER_FACTS } from './providerFacts';
  import { saveProviderKey } from './providerKeys';

  /** Connects an account in three steps: open the site, make a key, paste it. Also replaces a key that stopped working. */
  let {
    provider,
    replacing = false,
    submitLabel = 'Save key',
    autofocus = false,
    formId,
    busy = $bindable(false),
    ready = $bindable(false),
    onconnect,
    oncancel,
  }: {
    provider: BuiltinProvider;
    replacing?: boolean;
    submitLabel?: string;
    autofocus?: boolean;
    /** Set when the submit button is somewhere else, such as a dialog's footer. `busy` and `ready` say how to draw it. */
    formId?: string;
    busy?: boolean;
    ready?: boolean;
    /** Called when a key is submitted. What it returns runs once the key is saved, because saving changes the page. */
    onconnect: () => (notice: string) => void;
    oncancel?: () => void;
  } = $props();

  const facts = $derived(PROVIDER_FACTS[provider.id]);
  let key = $state('');
  let error = $state('');
  let input = $state<HTMLInputElement | null>(null);

  $effect(() => { ready = !!key.trim(); });

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !key.trim()) return;
    busy = true;
    error = '';
    const saved = onconnect();
    const result = await saveProviderKey(provider.id, key);
    busy = false;
    if (result.error) { error = result.error; input?.focus({ preventScroll: true }); return; }
    key = '';
    saved(result.notice ?? '');
  }

  function focusWhenAsked(node: HTMLInputElement) {
    if (!autofocus) return;
    requestAnimationFrame(() => { if (!node.form?.contains(document.activeElement)) node.focus({ preventScroll: true }); });
    // Bring the steps and the field into view once the row has finished opening.
    const timer = setTimeout(() => node.form?.scrollIntoView({ block: 'nearest', behavior: reducedMotionEnabled() ? 'auto' : 'smooth' }), motionMs(MOTION_MS.base) + 40);
    return { destroy: () => clearTimeout(timer) };
  }
</script>

<form id={formId} class="connect" aria-label="Provider key form" onsubmit={submit}>
  <div class="steps"><KeySteps site={facts.site} url={provider.keyUrl} steps={facts.steps} /></div>
  {#snippet buttons()}
    <button type="submit" class="btn-primary" disabled={busy || !key.trim()}>{busy ? 'Checking…' : submitLabel}</button>
    {#if oncancel}<button type="button" class="btn-ghost" disabled={busy} onclick={oncancel}>Cancel</button>{/if}
  {/snippet}
  <KeyField
    id="service-key-{provider.id}"
    bind:value={key}
    bind:input
    name={`${provider.label} API key`}
    label={replacing ? `Paste your new ${provider.label} key` : `Paste your ${provider.label} key here`}
    placeholder={provider.placeholder}
    {busy}
    invalid={!!error}
    describedby="service-key-{provider.id}-note"
    attach={focusWhenAsked}
    after={formId ? undefined : buttons}
  />
  {#if error}
    <div transition:slide={{ duration: motionMs(MOTION_MS.fast), easing: cubicOut }}><Callout severity="error" compact>{error}</Callout></div>
  {/if}
  <p id="service-key-{provider.id}-note" class="key-note">{KEY_NOTE}</p>
</form>

<style>
  .connect { display: grid; gap: var(--s-2); scroll-margin-bottom: 36px; }
  .steps { margin-bottom: var(--s-2); }
  .key-note { margin: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; text-wrap: pretty; }
</style>
