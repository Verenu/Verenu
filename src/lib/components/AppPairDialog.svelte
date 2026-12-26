<script lang="ts">
  import ApprovalDialog from './ApprovalDialog.svelte';
  import { askerText, durationText, type AccessClient } from '../appAccess';

  /** For an app that only asks to use dictation, so there is one thing to decide. */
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
</script>

<ApprovalDialog
  role="alertdialog"
  width={460}
  title={`Allow ${client.name} to use dictation?`}
  asker={askerText(client)}
  {code}
  duration={durationText(persistent)}
  {busy}
  {error}
  denyLabel={`Deny ${client.name}`}
  {ondeny}
>
  <p>It can record with your microphone when you ask it to, and gets the text. It cannot read your history, settings or keys.</p>
  {#snippet allow()}
    <button type="button" class="btn-ghost" disabled={busy || !allowReady} onclick={onapprove}>Allow</button>
  {/snippet}
</ApprovalDialog>

<style>
  p { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 8px 0 0; text-wrap: pretty; }
</style>
