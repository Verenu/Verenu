<script lang="ts">
  import { modalFocusTrap } from '../modalFocus';
  import { portal } from '../portal';
  import { modalBackdrop, modalCard, MOTION_PX, motionPx } from '../motion';
  import type { AccessClient } from '../appAccess';

  let { client, allowReady, busy, code, persistent = false, error = '', ondeny, onapprove }: {
    client: AccessClient;
    allowReady: boolean;
    busy: boolean;
    code: string;
    persistent?: boolean;
    error?: string;
    ondeny: () => void;
    onapprove: () => void;
  } = $props();
  let denyButton = $state<HTMLButtonElement | null>(null);

  function onKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || busy) return;
    event.preventDefault();
    ondeny();
  }
</script>

<svelte:window onkeydown={onKeydown} />
<button type="button" class="ui-modal-backdrop app-pair-backdrop" aria-label={`Deny ${client.name}`}
  use:portal disabled={busy} onclick={ondeny} in:modalBackdrop|global={{ duration: 180 }} out:modalBackdrop|global={{ duration: 160 }}></button>
<div class="ui-modal-card ui-modal-card--portalled app-pair-dialog" use:portal
  use:modalFocusTrap={{ active: true, initialFocus: () => denyButton, restoreFocus: () => null }}
  role="alertdialog" aria-modal="true" aria-labelledby="app-pair-title" aria-describedby="app-pair-body" tabindex="-1"
  in:modalCard|global={{ duration: 220, distance: motionPx(MOTION_PX.panel), scaleFrom: 0.97 }}
  out:modalCard|global={{ duration: 160, distance: motionPx(MOTION_PX.nudge), scaleFrom: 0.985 }}>
  <div class="ui-modal-head"><h2 id="app-pair-title" class="ui-modal-title app-name">Allow {client.name} to use dictation?</h2></div>
  <div class="ui-modal-body" id="app-pair-body">
    <p class="ui-modal-copy">{client.kind === 'browser_extension' ? 'A browser extension' : 'Another app on this device'} is asking, not Verenu itself.</p>
    <p class="ui-modal-copy">It can record with your microphone when you ask it to, and gets the text. It cannot read your history, settings or keys.</p>
    <p class="ui-modal-copy">Allow it only if it shows this same code:</p>
    <p class="app-pair-code" aria-label={`Code ${[...code].join(' ')}`}>{code}</p>
    <p class="ui-modal-copy">{persistent ? 'Access lasts until you remove it in Settings, Integrations.' : 'Access ends after one hour or when Verenu quits.'}</p>
    {#if error}<p class="app-pair-error" role="alert">{error}</p>{/if}
  </div>
  <div class="ui-modal-foot"><div class="ui-modal-actions">
    <button bind:this={denyButton} type="button" class="btn-ghost" disabled={busy} onclick={ondeny}>Deny</button>
    <button type="button" class="btn-primary" disabled={busy || !allowReady} onclick={onapprove}>Allow</button>
  </div></div>
</div>

<style>
  .app-pair-backdrop { border: 0; cursor: default; padding: 0; z-index: 160; }
  .app-pair-dialog { z-index: 161; }
  .app-name { overflow-wrap: anywhere; }
  .ui-modal-copy + .ui-modal-copy { margin-top: 0.6rem; }
  .app-pair-code { color: var(--ink-strong); font-family: var(--mono); font-size: 20px; margin: 0.6rem 0; user-select: text; }
  .app-pair-error { color: var(--danger); font-size: 12px; margin: 0.6rem 0 0; }
</style>
