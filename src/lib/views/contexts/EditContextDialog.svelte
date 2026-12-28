<script lang="ts">
  import { untrack } from 'svelte';
  import type { Context } from '../../stores';
  import { deleteContext, saveContextChanges, type ContextPatch } from '../../contextsStore.svelte';
  import { classifyIpcError } from '../../errors';
  import { phone } from '../../phone/phone.svelte';
  import Dialog from '../../components/Dialog.svelte';
  import IconEditor from './IconEditor.svelte';

  let { context, onclose }: { context: Context; onclose: () => void } = $props();

  const NAME_LIMIT = 30;
  const opened = untrack(() => ({ name: context.name, icon: context.icon, color: context.color }));
  let name = $state(opened.name);
  let icon = $state(opened.icon);
  let color = $state(opened.color);
  let input = $state<HTMLInputElement | null>(null);
  let error = $state('');
  let busy = $state(false);
  let armed = $state(false);

  async function run(work: () => Promise<void>) {
    busy = true;
    error = '';
    try { await work(); onclose(); } catch (reason) { const failure = classifyIpcError(reason); error = failure.kind === 'duplicate' ? `You already have a group called ${name.trim()}.` : failure.message; armed = false; } finally { busy = false; }
  }
  function save() {
    if (!name.trim()) { error = 'Give this group a name.'; return; }
    // Only what changed here, so an edit synced from another device in the meantime stays.
    const patch: ContextPatch = {};
    if (name.trim() !== opened.name) patch.name = name.trim();
    if (icon !== opened.icon) patch.icon = icon;
    if (color !== opened.color) patch.color = color;
    if (Object.keys(patch).length === 0) { onclose(); return; }
    void run(() => saveContextChanges(context.id, patch));
  }
  function remove() {
    if (!armed) { armed = true; return; }
    void run(() => deleteContext(context.id));
  }
</script>

<Dialog title={phone.on ? 'Edit group' : 'Edit context group'} width={440} {busy} class="modal-card context-modal" initialFocus={() => input} {onclose}>
  <div class="field">
    <label for="context-name">Name</label>
    <input id="context-name" class="ui-input" bind:this={input} bind:value={name} aria-label="Context group name" maxlength={NAME_LIMIT} autocomplete="off" onkeydown={(event) => { if (event.key === 'Enter') save(); }} />
    {#if error}<p class="save-error" role="alert">{error}</p>
    {:else if name.length >= NAME_LIMIT}<p class="limit" role="status">{NAME_LIMIT} characters is the limit</p>{/if}
  </div>
  <div class="field-title">Icon</div>
  <IconEditor bind:icon bind:color />
  {#if armed}<p class="confirm">Deleting {context.name} moves its words and snippets to Everywhere. Its apps and websites go back to using Everywhere too.</p>{/if}
  {#snippet footer()}
    {#if !context.is_everywhere}<button type="button" class={armed ? 'btn-danger delete' : 'btn-quiet delete'} disabled={busy} onclick={remove}>{armed ? 'Delete group' : 'Delete…'}</button>{/if}
    {#if !phone.on}<button type="button" class="btn-ghost" disabled={busy} onclick={onclose}>Cancel</button>{/if}
    <button type="button" class="btn-primary" disabled={busy} onclick={save}>{busy ? 'Saving…' : phone.on ? 'Save' : 'Save changes'}</button>
  {/snippet}
</Dialog>

<style>
  .field { display: grid; gap: 6px; }
  .field label, .field-title { color: var(--ink-strong); font-size: var(--fs-small); font-weight: 500; }
  .field-title { margin: var(--s-5) 0 var(--s-2); }
  .confirm { margin: var(--s-4) 0 0; }
  .limit { margin: 6px 0 0; color: var(--ink-mute); font-size: var(--fs-small); }
  .save-error { margin: 0; }
  .confirm, .save-error { font-size: var(--fs-small); line-height: 1.5; overflow-wrap: anywhere; }
  .confirm { color: var(--ink-soft); }
  .save-error { color: var(--danger); }
  .delete { margin-right: auto; }
</style>
