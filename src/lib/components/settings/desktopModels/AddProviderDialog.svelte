<script lang="ts">
  import { fade, scale } from 'svelte/transition';
  import { MOTION_MS, motionMs, reducedMotionEnabled } from '../../../motion';
  import { openExternal } from '../../../openExternal';
  import Dialog from '../../Dialog.svelte';
  import Icon from '../../Icon.svelte';
  import { BUILTIN_PROVIDERS, type BuiltinProviderId } from '../builtinProviders';
  import { KEY_NOTE, PROVIDER_FACTS, PROVIDER_ORDER } from '../providerFacts';
  import { saveProviderKey } from '../providerKeys';
  import { isAnthropicKey, providerOfKey } from './providerKeyPatterns';
  import ProviderLogo from './ProviderLogo.svelte';

  /** One field that takes a key of any provider, and the places to get one. */
  let { connected, want = null, replace = false, allowCustom = true, restoreFocus, onclose, onconnected, onmore, onown }: {
    connected: readonly string[];
    /** The provider someone already chose. */
    want?: BuiltinProviderId | null;
    /** Only asks for a new key of `want`. */
    replace?: boolean;
    allowCustom?: boolean;
    restoreFocus?: () => HTMLElement | null;
    onclose: () => void;
    onconnected: (id: BuiltinProviderId, notice: string, isNew: boolean) => void;
    onmore: () => void;
    onown: () => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  let chosen = $state(want);
  let key = $state('');
  let shown = $state(false);
  let busy = $state(false);
  let error = $state('');
  let input = $state<HTMLInputElement | null>(null);

  const nameOf = (id: BuiltinProviderId) => BUILTIN_PROVIDERS.find(entry => entry.id === id)!.label;
  const recognized = $derived(providerOfKey(key));
  const target = $derived(replace ? want : recognized ?? chosen);
  /** The key is there, but not whose it is. It goes nowhere until someone says so in the list. */
  const asking = $derived(!target && key.trim().length > 8);
  const ASK = 'Which provider is this key from?';
  /** What is wrong with sending this key to a provider, or nothing. */
  const mismatch = (id: BuiltinProviderId | null) => isAnthropicKey(key) ? `This key is from Anthropic.${replace ? '' : ' Add it under More providers.'}`
    : recognized && id && recognized !== id ? `This key is from ${nameOf(recognized)}.` : '';
  const COST = { free: 'Free', credit: '$50 credit', paid: 'Paid' } as const;
  const listed = $derived(replace && want ? [want] : PROVIDER_ORDER);
  /** Which button makes the key, on the site that was just opened. */
  const caption = $derived(busy ? 'Checking…' : mismatch(chosen) || (asking ? ASK : chosen ? PROVIDER_FACTS[chosen].steps[1] : replace ? 'Get a new one from' : 'Or get one from'));

  async function connect(id = target) {
    if (busy || !key.trim()) return;
    error = mismatch(id) || (id ? '' : ASK);
    if (error || !id) return;
    busy = true;
    const known = connected.includes(id);
    const result = await saveProviderKey(id, key);
    busy = false;
    if (result.error) { error = result.error; input?.focus({ preventScroll: true }); return; }
    const checked = result.notice?.startsWith('Key checked');
    onconnected(id, !checked ? result.notice ?? '' : known ? `New ${nameOf(id)} key saved.` : '', !known);
  }

  let before = 0;
  function oninput(event: Event) {
    error = '';
    // Pasting a key is all there is to do when it is clear where it goes. Someone who types one presses Enter.
    if (((event as InputEvent).inputType === 'insertFromPaste' || key.length - before > 8) && target && (replace || !mismatch(chosen))) void connect();
    before = key.length;
  }

  function choose(id: BuiltinProviderId) {
    chosen = id;
    if (key.trim()) return void connect(id);
    input?.focus({ preventScroll: true });
    void openExternal(BUILTIN_PROVIDERS.find(entry => entry.id === id)!.keyUrl);
  }
</script>

<Dialog title={replace && want ? `Replace ${nameOf(want)} key` : 'Add provider'} width={420} {busy} class="add-provider" initialFocus={() => input} {restoreFocus} {onclose}>
  <form class="key" class:bad={!!error} onsubmit={(event) => { event.preventDefault(); void connect(); }}>
    <span class="mark" aria-hidden="true">
      {#key target}<span in:scale={{ start: reducedMotionEnabled() ? 1 : 0.6, duration: motionMs(MOTION_MS.base) }}>{#if target}<ProviderLogo id={target} size={22} />{:else}<Icon name="key" size={16} />{/if}</span>{/key}
    </span>
    <input
      bind:this={input}
      bind:value={key}
      {oninput}
      class="ui-input"
      type={shown ? 'text' : 'password'}
      readonly={busy}
      placeholder={target ? `Paste your ${nameOf(target)} key` : 'Paste any key'}
      aria-label={target ? `${nameOf(target)} API key` : 'API key'}
      aria-invalid={error ? 'true' : undefined}
      aria-describedby="add-provider-note"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
    />
    {#if key}
      <span class="tools" transition:fade={{ duration: motionMs(MOTION_MS.fast) }}>
        <button type="button" class="icon-btn" aria-label={shown ? 'Hide the key' : 'Show the key'} aria-pressed={shown} onclick={() => (shown = !shown)}><Icon name={shown ? 'eyeOff' : 'eye'} size={15} /></button>
        <button type="submit" class="btn-primary btn-compact" disabled={busy}>Connect</button>
      </span>
    {/if}
  </form>
  <p class="caption" class:error role={error ? 'alert' : 'status'}>{error || caption}</p>
  <p id="add-provider-note" class="sr-only">{KEY_NOTE}</p>
  <div class="list">
    {#each listed as id (id)}
      {@const done = !replace && connected.includes(id)}
      <button type="button" class="line" class:chosen={chosen === id && !done} disabled={busy || done} onclick={() => choose(id)}>
        <ProviderLogo {id} size={22} />
        <span class="name">{nameOf(id)}</span>
        {#if done}<span class="sr-only">Connected</span><Icon name="check" size={15} />{:else if !asking}<span class="end">{COST[PROVIDER_FACTS[id].billing]}</span><Icon name="arrowUpRight" size={15} />{/if}
      </button>
    {/each}
    {#if !replace && allowCustom}
      <button type="button" class="line" disabled={busy} onclick={onmore}><span class="plain"><Icon name="more" size={14} /></span><span class="name">More providers</span><Icon name="chevronRight" size={15} /></button>
      <button type="button" class="line" disabled={busy} onclick={onown}><span class="plain"><Icon name="globe" size={14} /></span><span class="name">My own server</span><Icon name="chevronRight" size={15} /></button>
    {/if}
  </div>
</Dialog>

<style>
  .key { position: relative; }
  .key .ui-input { box-sizing: border-box; width: 100%; height: 40px; padding: 0 12px 0 42px; font-size: var(--fs-body); }
  .key:has(.tools) .ui-input { padding-right: 124px; }
  .key.bad .ui-input { border-color: var(--danger); }
  .mark { position: absolute; top: 9px; left: 11px; display: grid; width: 22px; height: 22px; color: var(--ink-faint); pointer-events: none; }
  .mark > span { display: grid; grid-area: 1 / 1; place-items: center; }
  .tools { position: absolute; top: 6px; right: 6px; display: flex; align-items: center; gap: 4px; }
  .caption { margin: 0; padding: 12px 10px 4px; color: var(--ink-mute); font-size: 12px; line-height: 1.4; }
  .caption.error { color: var(--danger); }
  .list { margin: 0 -2px; }
  .line { display: flex; align-items: center; gap: 10px; width: 100%; min-height: 38px; padding: 5px 10px; border: 0; border-radius: 7px; background: none; color: var(--ink); font: inherit; font-size: 13px; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .line:hover:not(:disabled), .line.chosen { background: var(--control-hover); }
  .line:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .line:disabled { cursor: default; }
  .line > :global(svg) { flex: none; color: var(--ink-faint); }
  .line:hover:not(:disabled) > :global(svg) { color: var(--ink); }
  .name { flex: 1; min-width: 0; overflow: hidden; font-weight: 500; text-overflow: ellipsis; white-space: nowrap; }
  .end { flex: none; color: var(--ink-mute); font-size: 12px; }
  .plain { display: grid; flex: none; place-items: center; width: 22px; height: 22px; color: var(--ink-mute); }
</style>
