<script lang="ts">
  import { tick } from 'svelte';
  import { fade } from 'svelte/transition';
  import { MOTION_MS, motionMs, unfold } from '../../motion';
  import { phone } from '../../phone/phone.svelte';
  import { presetLogoHtml } from '../../customProviderLogos';
  import { ACCOUNT_PLACEHOLDER, CUSTOM_PROVIDER_PRESETS, POPULAR_PRESET_IDS, displayHost, presetForUrl, type CustomProviderPreset } from '../../customProviderPresets';
  import { customProviderStore, refreshCustomProviders, type CustomProvider } from '../../customProviders.svelte';
  import { formatIpcError } from '../../errors';
  import { saveSetting } from '../../settings';
  import { getProviderLogo, getProviderPlate } from '../../setup/ProviderLogos';
  import { invoke } from '../../tauri';
  import Callout from '../Callout.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import Dialog from '../Dialog.svelte';
  import Disclosure from '../Disclosure.svelte';
  import Segmented from '../Segmented.svelte';
  import Toggle from '../Toggle.svelte';
  import type { BuiltinProvider, BuiltinProviderId } from './builtinProviders';
  import KeyField from './KeyField.svelte';
  import KeySteps from './KeySteps.svelte';
  import ModelIdInput from './ModelIdInput.svelte';
  import { KEY_NOTE, PROVIDER_FACTS } from './providerFacts';
  import ProviderTile from './ProviderTile.svelte';
  import ServiceConnect from './ServiceConnect.svelte';

  /** Adds a provider that is not on the page yet, or edits one that was added here: pick it, then connect it. */
  let { builtins, keyStatus, allowCustom = true, listed, connectBuiltin, restoreFocus, onchange, onsaved }: {
    /** Built-in services without a key. */
    builtins: BuiltinProvider[];
    keyStatus: Record<string, boolean>;
    allowCustom?: boolean;
    /** Services the page always shows. They only turn up here in a search. */
    listed: string[];
    connectBuiltin: (id: BuiltinProviderId) => (notice: string) => void;
    /** Where the keyboard goes afterwards, when this opens from another dialog. */
    restoreFocus?: () => HTMLElement | null;
    onchange: () => Promise<void>;
    onsaved: (id: string, notice: string) => void;
  } = $props();

  type Use = 'both' | 'speech' | 'cleanup';
  type Field = 'name' | 'address' | 'account' | 'speech' | 'cleanup' | 'key' | 'header' | 'headers' | 'options' | 'form';
  class FieldError extends Error {
    field: Field;
    constructor(field: Field, message: string) { super(message); this.field = field; }
  }

  /** The phone's page calls them services. */
  const NOUN = phone.on ? 'service' : 'provider';
  const OWN = phone.on ? 'Use your own address' : 'My own server';
  const FORM = 'add-service-form';
  const IN_MORE: Field[] = ['header', 'headers', 'options'];
  const FORMATS = { openai: 'OpenAI compatible', anthropic: 'Anthropic compatible', xai: 'xAI compatible' } as const;

  let step = $state<'closed' | 'pick' | 'builtin' | 'form'>('closed');
  let search = $state('');
  let searchEl = $state<HTMLInputElement | null>(null);
  let builtin = $state<BuiltinProvider | null>(null);
  /** The service picked from the list. Null for an address of your own, and while editing. */
  let preset = $state<CustomProviderPreset | null>(null);
  let draft = $state<CustomProvider | null>(null);
  /** What is saved now. Null until a new service has been added. */
  let original = $state<CustomProvider | null>(null);
  let account = $state('');
  let key = $state('');
  let speechModels = $state<string[]>([]);
  let cleanupModels = $state<string[]>([]);
  let speechDraft = $state('');
  let cleanupDraft = $state('');
  let headers = $state('{}');
  let options = $state('{}');
  let more = $state(false);
  let problem = $state<{ field: Field; text: string } | null>(null);
  let busy = $state(false);
  let ready = $state(false);
  let formEl = $state<HTMLFormElement | null>(null);

  export function openPicker() {
    search = '';
    step = 'pick';
  }

  /** Skips the list, for a server of your own. */
  export function openOwn() {
    startForm(null);
  }

  export function edit(provider: CustomProvider) {
    startForm(null, provider);
  }

  function close() {
    step = 'closed';
    key = '';
    problem = null;
  }

  function openBuiltin(item: BuiltinProvider) {
    builtin = item;
    step = 'builtin';
  }

  function startForm(from: CustomProviderPreset | null, saved?: CustomProvider) {
    const kept = saved ? $state.snapshot(saved) as CustomProvider : null;
    original = kept;
    preset = from;
    draft = kept ? structuredClone(kept) : {
      id: `custom:${crypto.randomUUID()}`,
      name: from?.name ?? '',
      protocol: from?.protocol ?? 'openai',
      base_url: from?.base_url ?? '',
      requires_key: from?.requires_key ?? true,
      supports_transcription: from?.supports_transcription ?? true,
      supports_cleanup: from?.supports_cleanup ?? true,
      auth_header: null, extra_headers: {}, body_overrides: null,
      transcription_models: from?.transcription_models.slice(0, 1) ?? [],
      cleanup_models: from?.cleanup_models.slice(0, 1) ?? [],
    };
    speechModels = [...draft!.transcription_models];
    cleanupModels = [...draft!.cleanup_models];
    speechDraft = ''; cleanupDraft = '';
    headers = JSON.stringify(draft!.extra_headers, null, 2);
    options = JSON.stringify(draft!.body_overrides ?? {}, null, 2);
    account = ''; key = ''; problem = null; more = false;
    step = 'form';
  }

  // ---- Picking ----

  const offered = $derived(allowCustom ? CUSTOM_PROVIDER_PRESETS.filter(item => item.id !== 'blank') : []);
  const rank = (id: string) => { const at = POPULAR_PRESET_IDS.indexOf(id); return at < 0 ? POPULAR_PRESET_IDS.length : at; };
  const popularFirst = (items: CustomProviderPreset[]) => [...items].sort((a, b) => rank(a.id) - rank(b.id));
  /** What a service can do is its heading, so no card has to repeat it. */
  const groups = $derived([
    { title: 'Speech', builtins: builtins.filter(item => !listed.includes(item.id)), presets: popularFirst(offered.filter(item => item.group !== 'local' && item.supports_transcription)) },
    { title: 'On your own computer', builtins: [], presets: popularFirst(offered.filter(item => item.group === 'local')) },
    { title: 'Cleanup only', builtins: [], presets: popularFirst(offered.filter(item => item.group !== 'local' && !item.supports_transcription)) },
  ].filter(group => group.builtins.length || group.presets.length));
  const query = $derived(search.trim().toLowerCase());
  const matches = $derived({
    builtins: query ? builtins.filter(item => `${item.label} ${item.id}`.toLowerCase().includes(query)) : [],
    presets: query ? offered.filter(item => `${item.name} ${item.id} ${item.base_url}`.toLowerCase().includes(query)) : [],
  });

  function onsearchkey(event: KeyboardEvent) {
    if (event.key !== 'Enter' || matches.builtins.length + matches.presets.length !== 1) return;
    event.preventDefault();
    if (matches.builtins[0]) openBuiltin(matches.builtins[0]);
    else startForm(matches.presets[0]);
  }

  // ---- The form ----

  const local = $derived(preset?.group === 'local');
  const ownAddress = $derived(!preset && !original);
  const needsAccount = $derived(!original && !!draft?.base_url.includes(ACCOUNT_PLACEHOLDER));
  /** A service from the list already knows its address and models, so they wait under More options. */
  const known = $derived(!!preset && !local);
  const use = $derived<Use>(!draft?.supports_transcription ? 'cleanup' : !draft.supports_cleanup ? 'speech' : 'both');
  const suggestions = $derived(preset ?? (original ? presetForUrl(original.base_url, original.protocol) : undefined));
  const suggestedCleanup = $derived(suggestions?.alt && draft?.protocol === suggestions.alt.protocol ? suggestions.alt.cleanup_models : suggestions?.cleanup_models ?? []);
  const formats = $derived(preset?.alt
    ? [{ value: preset.protocol, label: `${FORMATS[preset.protocol]} (recommended)` }, { value: preset.alt.protocol, label: FORMATS[preset.alt.protocol] }]
    : (Object.keys(FORMATS) as (keyof typeof FORMATS)[]).map(value => ({ value, label: FORMATS[value] })));
  const keySaved = $derived(!!original && !!keyStatus[original.id]);
  const canSubmit = $derived(!known || !draft?.requires_key || !!original || !!key.trim());

  /** Private addresses go nowhere worth naming. */
  function isPrivate(url: string): boolean {
    try {
      const host = new URL(url).hostname;
      return host === 'localhost' || host === '[::1]' || /^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(host);
    } catch { return true; }
  }
  const about = $derived.by(() => {
    if (!draft || !preset) return '';
    const does = use === 'both' ? 'Speech and cleanup.' : use === 'speech' ? 'Speech only.' : 'Cleanup only.';
    if (isPrivate(draft.base_url)) return does;
    const sends = use === 'both' ? 'Your recordings and text go' : use === 'speech' ? 'Your recordings go' : 'Your text goes';
    return `${does} ${sends} to ${displayHost(draft.base_url)}.`;
  });

  function setUse(next: Use) {
    if (!draft) return;
    draft.supports_transcription = next !== 'cleanup';
    draft.supports_cleanup = next !== 'speech';
  }

  function setFormat(next: CustomProvider['protocol']) {
    if (!draft) return;
    draft.protocol = next;
    const format = !preset?.alt ? null
      : next === preset.protocol ? { base_url: preset.base_url, cleanup_models: preset.cleanup_models }
      : next === preset.alt.protocol ? preset.alt : null;
    if (format) {
      draft.base_url = format.base_url;
      cleanupModels = format.cleanup_models.slice(0, 1);
    }
    if (next === 'anthropic') setUse('cleanup');
    else if (preset?.supports_transcription) draft.supports_transcription = true;
  }

  const list = (values: string[]) => [...new Set(values.flatMap(value => value.split(/[\n,]/)).map(value => value.trim()).filter(Boolean))];

  function parseObject(text: string, field: Field): Record<string, unknown> {
    let value: unknown;
    try { value = JSON.parse(text.trim() || '{}'); } catch { throw new FieldError(field, 'This is not valid JSON.'); }
    if (!value || typeof value !== 'object' || Array.isArray(value)) throw new FieldError(field, 'Write a JSON object, such as {"name": "value"}.');
    return value as Record<string, unknown>;
  }

  /** What would be saved. Throws at the first field that needs attention, in the order they appear. */
  function read(current: CustomProvider): CustomProvider {
    const name = current.name.trim();
    if (!name) throw new FieldError('name', 'Give it a name.');
    let base = current.base_url.trim().replace(/\/+$/, '');
    if (needsAccount) {
      if (!account.trim()) throw new FieldError('account', 'Enter your account ID.');
      base = base.replace(ACCOUNT_PLACEHOLDER, encodeURIComponent(account.trim()));
    }
    if (!/^https?:\/\/[^/\s]+/i.test(base)) throw new FieldError('address', 'Enter the full address, such as https://api.example.com/v1.');
    const speech = current.supports_transcription ? list([...speechModels, speechDraft]) : [];
    const cleanup = current.supports_cleanup ? list([...cleanupModels, cleanupDraft]) : [];
    if (!speech.length && !cleanup.length) throw new FieldError(current.supports_transcription ? 'speech' : 'cleanup', 'Add at least one model.');
    for (const [field, models] of [['speech', speech], ['cleanup', cleanup]] as const) {
      if (models.length > 100) throw new FieldError(field, 'Use at most 100 models.');
      if (models.some(model => model.length > 200)) throw new FieldError(field, 'A model name can have at most 200 characters.');
    }
    const extra = parseObject(headers, 'headers');
    if (Object.values(extra).some(value => typeof value !== 'string')) throw new FieldError('headers', 'Every header value must be text in quotes.');
    const body = parseObject(options, 'options');
    return {
      ...current, name, base_url: base,
      // Someone with an address of their own says whether it needs a key by pasting one.
      requires_key: ownAddress ? !!key.trim() : current.requires_key,
      auth_header: current.auth_header?.trim() || null,
      extra_headers: extra as Record<string, string>,
      body_overrides: Object.keys(body).length ? body : null,
      // One kind of model is enough. The provider is then only used for that.
      supports_transcription: speech.length > 0, supports_cleanup: cleanup.length > 0,
      transcription_models: speech, cleanup_models: cleanup,
    };
  }

  /** Checks a key with the service, then saves it. A key that could not be checked is still saved. */
  async function saveKey(provider: CustomProvider): Promise<string> {
    const pasted = key.trim();
    if (!pasted) return '';
    const checked = await invoke<{ status: 'valid' | 'invalid' | 'unknown'; message: string }>('validate_api_key', { provider: provider.id, key: pasted })
      .catch(() => ({ status: 'unknown' as const, message: '' }));
    if (checked.status === 'invalid') throw new FieldError('key', checked.message || `${provider.name} did not accept this key.`);
    await invoke('save_api_key', { provider: provider.id, key: pasted });
    return checked.status === 'valid' ? '' : ' Its key could not be checked. Try a dictation to be sure.';
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!draft || busy || !canSubmit) return;
    busy = true;
    problem = null;
    try {
      const provider = read($state.snapshot(draft) as CustomProvider);
      const isNew = !original;
      const moved = original && (original.base_url !== provider.base_url || original.protocol !== provider.protocol || original.auth_header !== provider.auth_header);
      if (moved && keySaved && provider.requires_key && !key.trim()) throw new FieldError('key', 'Paste the key again. Verenu clears a saved key when its address changes.');
      await refreshCustomProviders();
      await saveSetting('custom_providers', [...customProviderStore.providers.filter(item => item.id !== provider.id), provider]);
      let note = '';
      try {
        note = await saveKey(provider);
      } catch (error) {
        const reason = error instanceof FieldError ? error.message : formatIpcError(error, 'Could not save this key');
        // A new service that cannot be used is not left behind half connected.
        const undone = isNew && await invoke('delete_custom_provider', { provider: provider.id }).then(() => true, () => false);
        if (!undone) original = provider;
        await onchange();
        throw new FieldError('key', undone ? reason : `Everything else was saved, but the key was not. ${reason}`);
      }
      await onchange();
      close();
      onsaved(provider.id, `${provider.name} ${isNew ? 'added' : 'saved'}.${note}`);
    } catch (error) {
      problem = error instanceof FieldError ? { field: error.field, text: error.message } : { field: 'form', text: formatIpcError(error, `Could not save this ${NOUN}`) };
      if (IN_MORE.includes(problem.field) || (known && !['key', 'account', 'form'].includes(problem.field))) more = true;
      void tick().then(() => formEl?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus({ preventScroll: false }));
    } finally {
      busy = false;
    }
  }

  async function removeKey() {
    if (!original || busy) return;
    busy = true;
    problem = null;
    try {
      await invoke('delete_api_key', { provider: original.id });
      await onchange();
    } catch (error) {
      problem = { field: 'key', text: formatIpcError(error, 'Could not remove this key') };
    } finally {
      busy = false;
    }
  }

  function takeFocus(node: HTMLInputElement) {
    // The keyboard would hide half the sheet before anyone has read it.
    if (phone.on) return;
    // A frame later, so someone may already be typing in another field.
    requestAnimationFrame(() => { if (!node.form?.contains(document.activeElement)) node.focus({ preventScroll: true }); });
  }
  /** One field starts focused: the first one someone has to fill in. */
  const firstField = $derived<Field>(needsAccount ? 'account' : known || (original?.requires_key && !keySaved) ? 'key' : local ? 'address' : 'name');
  function focusFirst(node: HTMLInputElement, field: Field) { if (field === firstField) takeFocus(node); }
  function grow(node: HTMLTextAreaElement) {
    const fit = () => { node.style.height = 'auto'; node.style.height = `${node.scrollHeight + 2}px`; };
    fit();
    node.addEventListener('input', fit);
    return { destroy: () => node.removeEventListener('input', fit) };
  }

  const title = $derived(step === 'pick' ? phone.on ? 'Add a service' : 'More providers'
    : step === 'builtin' ? `Connect ${builtin?.label}`
    : original ? `Edit ${original.name}`
    : preset ? `${known ? 'Connect' : 'Add'} ${preset.name}` : OWN);
  const submitLabel = $derived(step === 'builtin' ? `Connect ${builtin?.label}` : original ? 'Save' : known ? `Connect ${preset?.name}` : preset ? `Add ${preset.name}` : `Add ${NOUN}`);
  const invalid = (field: Field) => problem?.field === field;
</script>

{#snippet tile(name: string, pick: () => void, logo: string | null, plate: 'bleed' | 'none' = 'none', color?: string)}
  <button type="button" class="tile" title={name} onclick={pick}>
    <ProviderTile {name} {logo} {plate} {color} small />
    <span>{name}</span>
  </button>
{/snippet}

{#snippet tiles(items: BuiltinProvider[], presets: CustomProviderPreset[])}
  <div class="tiles">
    {#each items as item (item.id)}{@render tile(item.label, () => openBuiltin(item), getProviderLogo(item.id), getProviderPlate(item.id))}{/each}
    {#each presets as item (item.id)}{@render tile(item.name, () => startForm(item), presetLogoHtml(item.id), 'none', item.color)}{/each}
  </div>
{/snippet}

{#snippet mark()}
  {#if step === 'builtin' && builtin}
    <ProviderTile name={builtin.label} logo={getProviderLogo(builtin.id)} plate={getProviderPlate(builtin.id)} small />
  {:else if suggestions}
    <ProviderTile name={suggestions.name} logo={presetLogoHtml(suggestions.id)} color={suggestions.color} small />
  {/if}
{/snippet}

{#snippet trouble(field: Field)}
  {#if problem?.field === field}
    <div id="{FORM}-{field}-error" transition:unfold={{ duration: motionMs(MOTION_MS.fast) }}><Callout severity="error" compact>{problem.text}</Callout></div>
  {/if}
{/snippet}

{#snippet addressField()}
  {#if draft}
    <div class="field">
      <label for="{FORM}-address">Address</label>
      <input id="{FORM}-address" class="ui-input" type="url" bind:value={draft.base_url} use:focusFirst={'address'} placeholder="https://api.example.com/v1" autocomplete="off" spellcheck="false" readonly={busy} aria-invalid={invalid('address') ? 'true' : undefined} />
      {@render trouble('address')}
    </div>
  {/if}
{/snippet}

{#snippet useField()}
  {#if draft && draft.protocol !== 'anthropic'}
    <div class="field">
      <span class="label">Use it for</span>
      <div><Segmented value={use} options={[{ value: 'both', label: 'Both' }, { value: 'speech', label: 'Speech' }, { value: 'cleanup', label: 'Cleanup' }]} label="Use it for" disabled={busy} onchange={setUse} /></div>
    </div>
  {/if}
{/snippet}

{#snippet modelFields()}
  {#if draft}
    <div class="pair">
      {#if draft.supports_transcription}
        <div class="field">
          <ModelIdInput id="{FORM}-speech" label="Speech model" bind:values={speechModels} bind:draft={speechDraft} placeholder="whisper-1" suggestions={suggestions?.transcription_models ?? []} disabled={busy} invalid={invalid('speech')} />
          {@render trouble('speech')}
        </div>
      {/if}
      {#if draft.supports_cleanup}
        <div class="field">
          <ModelIdInput id="{FORM}-cleanup" label="Cleanup model" bind:values={cleanupModels} bind:draft={cleanupDraft} placeholder={draft.protocol === 'anthropic' ? 'claude-haiku-4-5' : 'gpt-oss-20b'} suggestions={suggestedCleanup} disabled={busy} invalid={invalid('cleanup')} />
          {@render trouble('cleanup')}
        </div>
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet keyFields()}
  {#if draft && (draft.requires_key || ownAddress)}
    <div class="field">
      <KeyField
        id="{FORM}-key"
        bind:value={key}
        name="API key"
        label={original ? 'API key' : known ? `Paste your ${preset?.name} key here` : 'API key'}
        placeholder={keySaved ? 'Saved. Paste a new key to replace it' : ownAddress ? 'Leave empty if it needs none' : preset?.key_hint ?? ''}
        {busy}
        invalid={invalid('key')}
        attach={(node) => focusFirst(node, 'key')}
      />
      {@render trouble('key')}
      {#if known}<p class="note">{KEY_NOTE}</p>{/if}
      {#if keySaved}<div><button type="button" class="ui-link small" disabled={busy} onclick={removeKey}>Remove the saved key</button></div>{/if}
    </div>
  {/if}
{/snippet}

{#snippet technicalFields()}
  {#if draft}
    <div class="line">
      <span class="label">Format</span>
      <CompactSelect value={draft.protocol} options={formats} label="Format" onchange={setFormat} />
    </div>
    {#if original || local}
      <div class="line">
        <span class="label">Needs an API key</span>
        <Toggle checked={draft.requires_key} disabled={busy} label="Needs an API key" onchange={(on) => { if (draft) draft.requires_key = on; }} />
      </div>
    {/if}
    <div class="field">
      <label for="{FORM}-header">Key header</label>
      <input id="{FORM}-header" class="ui-input" bind:value={draft.auth_header} placeholder={draft.protocol === 'anthropic' ? 'x-api-key' : 'Authorization'} autocomplete="off" spellcheck="false" readonly={busy} aria-invalid={invalid('header') ? 'true' : undefined} />
    </div>
    <div class="field">
      <label for="{FORM}-headers">Extra headers (JSON)</label>
      <textarea id="{FORM}-headers" class="ui-input code" use:grow bind:value={headers} rows="1" spellcheck="false" readonly={busy} aria-invalid={invalid('headers') ? 'true' : undefined}></textarea>
      {@render trouble('headers')}
    </div>
    {#if draft.supports_cleanup}
      <div class="field">
        <label for="{FORM}-options">Extra cleanup options (JSON)</label>
        <textarea id="{FORM}-options" class="ui-input code" use:grow bind:value={options} rows="1" spellcheck="false" readonly={busy} aria-invalid={invalid('options') ? 'true' : undefined}></textarea>
        {@render trouble('options')}
      </div>
    {/if}
  {/if}
{/snippet}

{#snippet footer()}
  {#if step === 'pick'}
    {#if allowCustom}<button type="button" class="btn-ghost" onclick={() => startForm(null)}>{OWN}</button>{/if}
  {:else}
    <button type="submit" form={FORM} class="btn-primary" disabled={busy || (step === 'builtin' ? !ready : !canSubmit)}>{busy ? (key.trim() || step === 'builtin' ? 'Checking…' : 'Saving…') : submitLabel}</button>
  {/if}
{/snippet}

{#if step !== 'closed'}
  <Dialog
    {title}
    width={560}
    {busy}
    class="add-service"
    onclose={close}
    onback={step !== 'pick' && !original ? openPicker : undefined}
    backLabel="Back to the list"
    mark={step === 'builtin' || (step === 'form' && suggestions) ? mark : undefined}
    initialFocus={() => searchEl}
    {restoreFocus}
    {footer}
  >
    {#if step === 'pick'}
      <div class="step" role="group" aria-label="Choose a {NOUN}" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>
        <input bind:this={searchEl} use:takeFocus class="ui-input" type="search" bind:value={search} placeholder="Search {NOUN}s" aria-label="Search {NOUN}s" autocomplete="off" spellcheck="false" onkeydown={onsearchkey} />
        <div class="list scroll-styled">
          {#if query}
            {#if matches.builtins.length || matches.presets.length}
              {@render tiles(matches.builtins, matches.presets)}
            {:else}
              <p class="body-text none" role="status">Nothing matches "{search.trim()}". {phone.on ? 'Any service with an OpenAI-style address works with your own address.' : 'Anything with an OpenAI-style address works as your own server.'}</p>
            {/if}
          {:else}
            {#each groups as group (group.title)}
              <h3 class="group">{group.title}</h3>
              {@render tiles(group.builtins, group.presets)}
            {/each}
          {/if}
        </div>
      </div>
    {:else if step === 'builtin' && builtin}
      {@const item = builtin}
      <div class="step" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>
        <p class="body-text">{PROVIDER_FACTS[item.id].costDetail} {PROVIDER_FACTS[item.id].privacy}</p>
        <ServiceConnect provider={item} autofocus={!phone.on} formId={FORM} bind:busy bind:ready onconnect={() => { const saved = connectBuiltin(item.id); return (notice) => { close(); saved(notice); }; }} />
      </div>
    {:else if draft}
      {#key draft.id}
        <form id={FORM} bind:this={formEl} class="step" aria-label={phone.on ? 'Service details' : 'Provider details'} novalidate onsubmit={submit} oninput={() => (problem = null)} in:fade={{ duration: motionMs(MOTION_MS.fast) }}>
          {#if about && !local}<p class="body-text">{about}</p>{/if}
          {#if local && preset}
            <p class="body-text">{about} {#each preset.note.split('`') as part, index}{#if index % 2}<code>{part}</code>{:else}{part}{/if}{/each}</p>
          {/if}

          {#if known && preset}
            {#if preset.docs}<KeySteps site={displayHost(preset.docs).replace(/^www\./, '')} url={preset.docs} steps={['Sign in or make an account', 'Make an API key and copy it']} />{/if}
            {#if needsAccount}
              <div class="field">
                <label for="{FORM}-account">Account ID</label>
                <input id="{FORM}-account" class="ui-input" bind:value={account} use:focusFirst={'account'} autocomplete="off" spellcheck="false" readonly={busy} aria-invalid={invalid('account') ? 'true' : undefined} />
                {@render trouble('account')}
                <p class="note">It is in the address of your dashboard, after {displayHost(preset.docs ?? '')}.</p>
              </div>
            {/if}
            {@render keyFields()}
          {:else}
            <div class="pair">
              {#if !local}
                <div class="field">
                  <label for="{FORM}-name">Name</label>
                  <input id="{FORM}-name" class="ui-input" bind:value={draft.name} use:focusFirst={'name'} maxlength="40" autocomplete="off" readonly={busy} aria-invalid={invalid('name') ? 'true' : undefined} />
                  {@render trouble('name')}
                </div>
              {/if}
              {@render addressField()}
            </div>
            {#if !local}{@render useField()}{/if}
            {@render modelFields()}
            {@render keyFields()}
          {/if}

          <Disclosure label="More options" id="{FORM}-more" bind:open={more}>
            <div class="more">
              {#if known}
                {#if !needsAccount}{@render addressField()}{/if}
                {@render useField()}
                {@render modelFields()}
              {:else if local}
                {@render useField()}
              {/if}
              {@render technicalFields()}
            </div>
          </Disclosure>
          {@render trouble('form')}
        </form>
      {/key}
    {/if}
  </Dialog>
{/if}

<style>
  .step { display: grid; gap: var(--s-4); min-width: 0; }
  .body-text { margin: 0; color: var(--ink-soft); font-size: var(--fs-body); line-height: 1.5; text-wrap: pretty; overflow-wrap: anywhere; }
  .body-text code { padding: 1px 5px; border-radius: 4px; background: var(--paper-2); font-family: var(--mono); font-size: 0.92em; }
  .note { margin: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; text-wrap: pretty; }

  /* The list keeps its height while a search narrows it, so the dialog does not jump under the pointer. */
  /* Fades out above the footer. The padding lets the last row scroll clear of the fade. */
  .list { box-sizing: border-box; height: min(440px, calc(100vh - 260px)); margin: 0 -8px; padding-bottom: 28px; overflow-y: auto; overscroll-behavior: contain; -webkit-mask: linear-gradient(to top, transparent, #000 28px); mask: linear-gradient(to top, transparent, #000 28px); }
  .group { margin: 0; padding: var(--s-4) 8px 6px; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; }
  .group:first-child { padding-top: 0; }
  .tiles { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 2px; }
  .tile { display: flex; align-items: center; gap: 10px; min-width: 0; min-height: 44px; padding: 6px 8px; border: 0; border-radius: var(--r-sm); background: transparent; color: var(--ink-strong); font: inherit; font-size: var(--fs-body); font-weight: 500; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .tile > span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tile:hover { background: var(--control-hover); }
  .tile:active { background: var(--control-active); }
  .tile:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .none { padding: 4px 8px; }

  .field { display: grid; gap: 6px; align-content: start; min-width: 0; }
  .field > label, .label { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .field .ui-input { width: 100%; box-sizing: border-box; min-height: 36px; font-size: var(--fs-body); }
  .ui-input[aria-invalid] { border-color: var(--danger); }
  .code { font-family: var(--mono); font-size: var(--fs-small); resize: none; overflow: hidden; }
  .pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: var(--s-4); }
  .line { display: flex; align-items: center; justify-content: space-between; gap: var(--s-4); min-height: 32px; }
  .more { display: grid; gap: var(--s-4); padding: var(--s-3) 0 4px; }
  .small { font-size: var(--fs-small); color: var(--ink-soft); }

  @media (max-width: 620px) {
    .tiles { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  }
</style>
