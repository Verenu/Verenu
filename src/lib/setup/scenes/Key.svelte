<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  import { openExternal } from '../../openExternal';
  import { computerWord } from '../words';
  import { FIRST_PROVIDERS, MORE_PROVIDERS, setupProvider } from '../setupData';
  import { isAnthropicKey, providerOfKey } from '../../components/settings/desktopModels/providerKeyPatterns';
  import { openSetupSettings } from '../../settingsNavigation';
  import { nextDownload, sizeLabel } from '../speechPlan';
  import { localSttStore } from '../../localSttStore.svelte';
  import type { KeyProvider, SetupFlow } from '../setupFlow.svelte';
  import KeyGuide from './KeyGuide.svelte';
  import LanguagePick from './LanguagePick.svelte';

  let { flow, onnext, ondevice }: { flow: SetupFlow; onnext: () => void; ondevice: () => void } = $props();

  const first = FIRST_PROVIDERS.map(setupProvider);
  const more = MORE_PROVIDERS.map(setupProvider);
  let unfolded = $state(false);
  let draft = $state('');
  let shown = $state(false);
  let guide = $state(false);
  let field = $state<HTMLInputElement>();
  let list = $state<HTMLElement>();

  const chosen = $derived(setupProvider(flow.keyProvider));
  /** Nobody has to look for the one that is picked. */
  const showsMore = $derived(unfolded || MORE_PROVIDERS.includes(flow.keyProvider));
  const checking = $derived(flow.keySaving || flow.keyCheck.status === 'checking');
  const saved = $derived(flow.hasKey && !draft.trim());
  const refused = $derived(flow.keyCheck.status === 'invalid' && !saved);
  const download = $derived(flow.plan ? nextDownload(flow.plan, localSttStore.models) : null);

  function typed() {
    // The first letters of a key say whose it is. A bare "sk-" does not: several services use it.
    const match = providerOfKey(draft);
    if (match && match !== flow.keyProvider) choose(match);
  }

  function choose(id: KeyProvider) {
    if (MORE_PROVIDERS.includes(id)) unfolded = true; // and it stays open, so the list does not jump
    flow.chooseKey(id);
  }

  async function unfold() {
    unfolded = true;
    await tick(); // the button is gone, so its focus goes to what it opened
    list?.querySelector<HTMLInputElement>(`input[value="${MORE_PROVIDERS[0]}"]`)?.focus();
  }

  let gone = false;
  onDestroy(() => { gone = true; });

  onMount(() => {
    // Saved in Settings, so what is still in the field must not replace it.
    const heard = (event: Event) => { if ((event as CustomEvent<{ provider?: string } | null>).detail?.provider === flow.keyProvider) draft = ''; };
    window.addEventListener('verenu:api-key-saved', heard);
    return () => window.removeEventListener('verenu:api-key-saved', heard);
  });

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (checking) return;
    if (saved) { flow.chooseKey(flow.keyProvider); onnext(); return; }
    if (!draft.trim()) return;
    // Never hand a key to a service it cannot be from. Only OpenAI and OpenRouter use "sk-", and only AssemblyAI has nothing but 32 digits.
    const text = draft.trim();
    const fits = /^sk-/.test(text) ? ['openai', 'openrouter'] : /^[0-9a-f]{32}$/i.test(text) ? ['assemblyai'] : [flow.keyProvider];
    if (isAnthropicKey(draft)) {
      unfolded = true; // that is where the way to Settings is
      flow.keyError = 'That key is from Anthropic. Connect it in Settings, below.';
      return;
    }
    const from = providerOfKey(draft);
    if (from ? from !== flow.keyProvider : !fits.includes(flow.keyProvider)) {
      unfolded = true;
      flow.keyError = `That is not a key from ${chosen.name}. Pick who it is from.`;
      return;
    }
    const accepted = await flow.saveKey(draft);
    // Checking can take a while, and they may have gone somewhere else by then.
    if (gone || flow.scene !== 'key') return;
    if (accepted) onnext();
    else field?.focus();
  }

  function getKey() {
    void openExternal(chosen.keyUrl);
    field?.focus();
  }
</script>

<h1 tabindex="-1">Paste your key.</h1>
<form onsubmit={submit}>
  <div class="providers" role="radiogroup" bind:this={list} aria-label="Who the key is from">
    {#each first as provider (provider.id)}{@render row(provider)}{/each}
    {#if showsMore}
      {#each more as provider (provider.id)}{@render row(provider)}{/each}
    {:else}
      <button type="button" class="others" aria-expanded="false" disabled={checking} onclick={unfold}>{more.map((provider) => provider.name).join(', ')}<Icon name="chevronDown" size={16} /></button>
    {/if}
  </div>
  <div class="field">
    <input
      class="key-input" type={shown ? 'text' : 'password'} autocomplete="off" autocapitalize="off" spellcheck="false"
      placeholder={saved ? `Your ${chosen.name} key is saved` : `${chosen.name} key`} aria-label="{chosen.name} API key" aria-describedby="key-note" aria-invalid={refused}
      data-first bind:this={field} bind:value={draft} oninput={typed} disabled={checking}
    />
    {#if draft}<button type="button" class="btn-quiet" onclick={() => (shown = !shown)}>{shown ? 'Hide' : 'Show'}</button>{/if}
  </div>
  {#if flow.keyError || refused}
    <p id="key-note" class="note bad" role="alert">{flow.keyError || `${chosen.name} didn't accept that key. Copy the whole key and paste it again.`}</p>
  {:else}
    <p id="key-note" class="note">Kept in this {computerWord}'s password store, and only sent to {chosen.name}.</p>
  {/if}
  <div class="acts">
    {#if draft.trim() || saved || checking}
      <button class="btn-primary main" type="submit" data-primary disabled={checking}>{checking ? 'Checking' : saved ? 'Continue' : 'Use this key'}</button>
    {:else}
      <button class="btn-primary main" type="button" onclick={getKey}>Get a key from {chosen.name}</button>
      <button class="btn-quiet main" type="button" onclick={() => (guide = true)}>Show me how</button>
    {/if}
  </div>
  {#if flow.plan}
    <p class="note">No key? <button type="button" class="ui-link" onclick={ondevice}>{download ? `Download the free speech model, ${sizeLabel(download.sizeMb)}` : 'Use the free speech model'}</button></p>
  {/if}
  {#if showsMore}<p class="note">Another service? <button type="button" class="ui-link" onclick={() => openSetupSettings('models')}>Connect it in Settings</button></p>{/if}
  <LanguagePick {flow} />
</form>

{#snippet row(provider: ReturnType<typeof setupProvider>)}
  <label>
    <input type="radio" name="provider" value={provider.id} checked={flow.keyProvider === provider.id} disabled={checking} onchange={() => choose(provider.id)} />
    <span class="name">{provider.name}</span>
    {#if provider.id === 'groq'}<span class="ui-badge ui-badge--voice">Recommended</span>{/if}
    <span class="cost">{flow.keys[provider.id] ? 'Key saved' : provider.cost}</span>
  </label>
{/snippet}

{#if guide}<KeyGuide provider={chosen} onopen={() => { guide = false; getKey(); }} onclose={() => (guide = false)} />{/if}

<style>
  .providers { margin-bottom: 14px; }
  .providers label { display: flex; align-items: center; gap: 12px; min-height: 46px; border-bottom: 1px solid var(--line); cursor: pointer; }
  .providers input { appearance: none; -webkit-appearance: none; flex: none; width: 16px; height: 16px; margin: 0; border: 1.5px solid var(--ink-faint); border-radius: 50%; }
  .providers input:checked { border: 5px solid var(--accent); }
  .providers input:focus-visible { outline: 2px solid var(--focus); outline-offset: 3px; }
  .others {
    display: flex; align-items: center; justify-content: space-between; width: 100%; min-height: 46px; padding: 0 0 0 28px; border: 0; border-bottom: 1px solid var(--line);
    background: none; color: var(--ink-soft); font: inherit; font-size: 15px; text-align: left; cursor: pointer;
  }
  .others:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .name { color: var(--ink); font-weight: 500; font-size: 15px; }
  .cost { margin-left: auto; text-align: right; color: var(--ink-mute); font-size: 14px; }
  .field { position: relative; }
  .key-input {
    width: 100%; height: 48px; box-sizing: border-box; padding: 0 76px 0 14px; border: 1px solid var(--line-strong); border-radius: var(--r-sm);
    background: var(--card); color: var(--ink); font: 15px var(--sans); user-select: text; -webkit-user-select: text;
  }
  .key-input::placeholder { color: var(--ink-mute); }
  .key-input:focus { outline: 2px solid var(--focus); outline-offset: 1px; }
  .key-input[aria-invalid='true'] { border-color: var(--danger); }
  .field button { position: absolute; top: 6px; right: 6px; height: 36px; }
  .bad { color: var(--danger); }
</style>
