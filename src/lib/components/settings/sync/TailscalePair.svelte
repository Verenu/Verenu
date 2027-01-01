<script lang="ts">
  import { formatSyncError } from '../../../errors';
  import { invoke } from '../../../tauri';

  let { detectedIp, port, uuid, pairing, onpaired }: {
    detectedIp: string;
    port: number | undefined;
    uuid: string;
    pairing: boolean;
    onpaired: () => void;
  } = $props();

  let typedIp = $state('');
  /** Someone with several addresses can use another one than Verenu found. */
  let ownAddress = $state(false);
  let other = $state('');
  let busy = $state(false);
  let error = $state('');
  let copied = $state(false);
  let manual = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const ip = $derived((ownAddress || !detectedIp ? typedIp.trim() : '') || detectedIp);
  const details = $derived(ip && port ? `verenu-sync://${uuid}@${ip}:${port}` : '');

  $effect(() => () => clearTimeout(timer));

  async function copy() {
    try {
      await navigator.clipboard.writeText(details);
      copied = true;
      manual = false;
      clearTimeout(timer);
      timer = setTimeout(() => (copied = false), 2200);
    } catch { manual = true; }
  }

  async function pair(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = '';
    try {
      await invoke('sync_pair_connection', { details: other });
      other = '';
      onpaired();
    } catch (err) {
      error = formatSyncError(err, 'Could not pair');
    } finally { busy = false; }
  }
</script>

<div class="tailscale">
  <p class="lead">For devices on different networks. Both need Tailscale, signed in to the same account. Do this on one of them.</p>
  {#if !detectedIp || ownAddress}
    <label for="sync-own-ip">Tailscale IPv4 address of this device</label>
    <input id="sync-own-ip" class="ui-input" bind:value={typedIp} placeholder={detectedIp || '100.x.x.x'} spellcheck="false" autocomplete="off" inputmode="decimal" />
    <p class="hint">{detectedIp ? 'Copy it from the Tailscale app.' : 'Not detected. Copy it from the Tailscale app.'}</p>
  {/if}

  <form onsubmit={pair}>
    <label for="sync-other-details">Paste the other device's details</label>
    <div class="field">
      <input id="sync-other-details" class="ui-input" bind:value={other} oninput={() => (error = '')} placeholder="verenu-sync://…" spellcheck="false" autocomplete="off" autocapitalize="none" disabled={busy} aria-describedby="sync-other-help" />
      <button type="submit" class="btn-primary" disabled={busy || pairing || !other.trim()}>{busy ? 'Connecting…' : 'Pair'}</button>
    </div>
    {#if error}<p class="hint error" role="alert">{error}</p>
    {:else}<p class="hint" id="sync-other-help">On the other device, open this same place and choose Copy details. Leave it open until you have typed the code.</p>{/if}
  </form>

  <div class="own">
    <div>
      <span class="own-label">This device's details</span>
      <span class="own-address">{ip ? `${ip}${port ? `:${port}` : ''}` : 'Needs an address first'}</span>
      {#if detectedIp}<button type="button" class="ui-link" onclick={() => { ownAddress = !ownAddress; typedIp = ''; }}>{ownAddress ? 'Use detected' : 'Change'}</button>{/if}
    </div>
    <button type="button" class="btn-ghost" onclick={() => void copy()} disabled={!details}>{copied ? 'Copied' : 'Copy details'}</button>
  </div>
  {#if manual}
    <input class="ui-input manual" value={details} readonly aria-label="This device's connection details" onfocus={(event) => event.currentTarget.select()} />
    <p class="hint error" role="alert">Could not copy. Select the text and copy it yourself.</p>
  {/if}
</div>

<style>
  .tailscale { padding: 2px 0 12px; }
  .lead { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 0 0 14px; max-width: 60ch; }
  label { color: var(--ink-strong); display: block; font-size: var(--fs-small); font-weight: 500; margin-bottom: 6px; }
  input { box-sizing: border-box; min-width: 0; width: 100%; }
  form { margin-top: 4px; }
  .field { display: flex; gap: 8px; }
  .hint { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; margin: 6px 0 14px; overflow-wrap: anywhere; }
  .hint.error { color: var(--danger); }
  .own { align-items: center; border-top: 1px solid var(--line-soft); display: flex; font-size: var(--fs-small); gap: 12px; justify-content: space-between; padding-top: 12px; }
  .own > div { min-width: 0; }
  .own-label { color: var(--ink-strong); display: block; font-size: var(--fs-small); font-weight: 500; }
  .own-address { color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; overflow-wrap: anywhere; user-select: text; }
  .own button { flex: 0 0 auto; }
  .manual { margin-top: 10px; }
</style>
