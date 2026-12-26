<script lang="ts">
  import { modalFocusTrap } from '../modalFocus';
  import { portal } from '../portal';
  import { modalBackdrop, modalCard, MOTION_PX, motionPx } from '../motion';
  import { onMount } from 'svelte';
  import Toggle from './Toggle.svelte';
  import { ACCESS_PERMISSIONS, NEVER_IN_ALLOW_ALL, type AccessClient } from '../appAccess';

  let { allowReady, busy, code, persistent = false, client = null, error = '', ondeny, onapprove }: {
    allowReady: boolean;
    busy: boolean;
    code: string;
    persistent?: boolean;
    client?: AccessClient | null;
    error?: string;
    ondeny: () => void;
    onapprove: (scopes: string[]) => void;
  } = $props();
  let denyButton = $state<HTMLButtonElement | null>(null);
  let selected = $state<string[]>([]);
  // A named app starts with nothing switched on; an agent starts with reading.
  onMount(() => { if (!client) selected = ['metadata']; });
  const permissions = $derived(client ? ACCESS_PERMISSIONS.filter(({ id }) => client.scopes.includes(id)) : ACCESS_PERMISSIONS);
  const allowAll = $derived(permissions.map(({ id }) => id).filter((id) => !NEVER_IN_ALLOW_ALL.includes(id)));

  function onKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || busy) return;
    event.preventDefault();
    ondeny();
  }
</script>

<svelte:window onkeydown={onKeydown} />
<button type="button" class="ui-modal-backdrop agent-pair-backdrop" aria-label="Deny agent access"
  use:portal disabled={busy} onclick={ondeny} in:modalBackdrop|global={{ duration: 180 }} out:modalBackdrop|global={{ duration: 160 }}></button>
<div class="ui-modal-card ui-modal-card--portalled agent-pair-dialog" use:portal
  use:modalFocusTrap={{ active: true, initialFocus: () => denyButton, restoreFocus: () => null }}
  role="dialog" aria-modal="true" aria-labelledby="agent-pair-title" aria-describedby="agent-pair-body" tabindex="-1"
  in:modalCard|global={{ duration: 220, distance: motionPx(MOTION_PX.panel), scaleFrom: 0.97 }}
  out:modalCard|global={{ duration: 160, distance: motionPx(MOTION_PX.nudge), scaleFrom: 0.985 }}>
  <div class="ui-modal-head"><h2 id="agent-pair-title" class="ui-modal-title agent-name">{client ? `Allow access for ${client.name}?` : 'Allow agent access?'}</h2></div>
  <div class="ui-modal-body"><p id="agent-pair-body" class="ui-modal-copy">Check that the code matches the one shown by {client?.name ?? 'the agent'}: <strong class="agent-code">{code}</strong>. Choose what this {client ? 'app' : 'agent'} can access. {persistent ? 'It requests long-term access that persists until revoked, including after Verenu restarts.' : 'Access expires after one hour or when Verenu quits.'} Read access includes history metadata.</p>
    <div class="agent-permissions">
      {#each permissions as permission (permission.id)}
        <div class="agent-permission"><span>{permission.label}</span><Toggle checked={selected.includes(permission.id)} label={permission.label} disabled={busy} onchange={(enabled) => { selected = enabled ? [...selected, permission.id] : selected.filter((id) => id !== permission.id); }} /></div>
      {/each}
    </div>
    {#if persistent}<p class="ui-modal-copy">Anyone with its token can use its permissions until access is revoked.</p>{/if}
    <p class="ui-modal-copy">Deleting also requires permission to change the affected area. Provider tests may incur charges.</p>
    {#if error}<p class="agent-error" role="alert">{error}</p>{/if}
  </div>
  <div class="ui-modal-foot"><div class="ui-modal-actions">
    <button bind:this={denyButton} type="button" class="btn-ghost" disabled={busy} onclick={ondeny}>Deny</button>
    {#if allowAll.length}<button type="button" class="btn-ghost" disabled={busy || !allowReady} onclick={() => onapprove(allowAll)}>Allow all except dictation</button>{/if}
    <button type="button" class="btn-primary" disabled={busy || !allowReady || (!!client && !selected.length)} onclick={() => onapprove(selected)}>Allow selected</button>
  </div></div>
</div>

<style>
  .agent-pair-backdrop { border: 0; cursor: default; padding: 0; z-index: 160; }
  .agent-pair-dialog { z-index: 161; }
  .ui-modal-actions { flex-wrap: wrap; }
  .agent-name { overflow-wrap: anywhere; }
  .agent-code { font-family: var(--mono); font-weight: 600; }
  .agent-error { color: var(--danger); font-size: 12px; margin: 0.6rem 0 0; }
  .agent-permissions { display: grid; gap: 0.65rem; margin: 1rem 0; }
  .agent-permission { display: flex; align-items: center; justify-content: space-between; gap: 1rem; }
</style>
