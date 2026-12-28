<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from '../Icon.svelte';

  /** A pasted key: hidden while it is typed, with a button to look at it. */
  let {
    id,
    value = $bindable(''),
    name,
    label,
    placeholder = '',
    busy = false,
    invalid = false,
    describedby,
    input = $bindable(null),
    attach,
    after,
  }: {
    id: string;
    value?: string;
    /** What a screen reader calls the field, such as "Groq API key". */
    name: string;
    label: string;
    placeholder?: string;
    busy?: boolean;
    invalid?: boolean;
    describedby?: string;
    input?: HTMLInputElement | null;
    /** Runs when the field appears, for focus. */
    attach?: (node: HTMLInputElement) => void | { destroy: () => void };
    /** Buttons on the same line. */
    after?: Snippet;
  } = $props();

  let shown = $state(false);
  const onappear = (node: HTMLInputElement) => attach?.(node);
</script>

<label class="key-label" for={id}>{label}</label>
<div class="key-line">
<div class="key-field">
  <input
    bind:this={input}
    {id}
    class="ui-input key-input"
    type={shown ? 'text' : 'password'}
    bind:value
    use:onappear
    autocomplete="off"
    autocapitalize="off"
    spellcheck="false"
    {placeholder}
    readonly={busy}
    aria-label={name}
    aria-invalid={invalid ? 'true' : undefined}
    aria-describedby={describedby}
  />
  <button type="button" class="icon-btn reveal" aria-label={shown ? 'Hide the key' : 'Show the key'} aria-pressed={shown} onclick={() => (shown = !shown)}><Icon name={shown ? 'eyeOff' : 'eye'} size={15} /></button>
</div>
{@render after?.()}
</div>

<style>
  .key-label { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .key-line { display: flex; flex-wrap: wrap; gap: var(--s-2); }
  .key-field { position: relative; flex: 1 1 200px; min-width: 0; }
  .reveal { position: absolute; top: 4px; right: 4px; width: 28px; height: 28px; }
  .key-input { width: 100%; height: 36px; box-sizing: border-box; padding: 0 38px 0 12px; }
  .key-input[aria-invalid] { border-color: var(--danger); }
</style>
