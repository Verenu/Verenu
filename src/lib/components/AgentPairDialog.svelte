<script lang="ts">
  import { onMount } from 'svelte';
  import ApprovalDialog from './ApprovalDialog.svelte';
  import Toggle from './Toggle.svelte';
  import { ACCESS_PERMISSIONS, NEVER_IN_ALLOW_ALL, askerText, durationText, type AccessClient } from '../appAccess';

  /** One switch for each permission: for agents, and for apps that ask for more than dictation. */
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

  const NOTES: Record<string, string> = {
    metadata: 'Also when and where you dictated, not the words.',
    destructive: 'Only where it can also make changes.',
    provider_calls: 'Your provider may charge for these.',
  };
  let selected = $state<string[]>([]);
  // A named app starts with nothing switched on; an agent starts with reading.
  onMount(() => { if (!client) selected = ['metadata']; });
  const permissions = $derived(client ? ACCESS_PERMISSIONS.filter(({ id }) => client.scopes.includes(id)) : ACCESS_PERMISSIONS);
  const allowAll = $derived(permissions.map(({ id }) => id).filter((id) => !NEVER_IN_ALLOW_ALL.includes(id)));

  function choose(id: string, on: boolean) {
    selected = on ? [...selected, id] : selected.filter((other) => other !== id);
  }
</script>

<ApprovalDialog
  width={permissions.length > 4 ? 680 : 460}
  title={client ? `Allow access for ${client.name}?` : 'Allow agent access?'}
  asker={askerText(client)}
  {code}
  duration={`${durationText(persistent)}${persistent ? ' Anyone with its token can use it.' : ''}`}
  {busy}
  {error}
  denyLabel="Deny agent access"
  {ondeny}
>
  <h3 id="agent-can">What it can do</h3>
  <ul aria-labelledby="agent-can">
    {#each permissions as permission (permission.id)}
      <li>
        <div><span>{permission.label}</span>{#if NOTES[permission.id]}<small>{NOTES[permission.id]}</small>{/if}</div>
        <Toggle checked={selected.includes(permission.id)} label={permission.label} disabled={busy} onchange={(on) => choose(permission.id, on)} />
      </li>
    {/each}
  </ul>
  {#snippet allow()}
    {#if allowAll.length}<button type="button" class="btn-ghost" disabled={busy || !allowReady} onclick={() => onapprove(allowAll)}>Allow all except dictation</button>{/if}
    <button type="button" class="btn-ghost" disabled={busy || !allowReady || (!!client && !selected.length)} onclick={() => onapprove(selected)}>Allow selected</button>
  {/snippet}
</ApprovalDialog>

<style>
  h3 { color: var(--ink-strong); font-size: 13px; font-weight: 600; line-height: 1.4; margin: 12px 0 2px; }
  ul { column-gap: 28px; display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr)); list-style: none; margin: 0; padding: 0; }
  li { align-items: center; border-bottom: 1px solid var(--line-soft); display: flex; gap: 12px; justify-content: space-between; min-height: 40px; padding: 6px 0; }
  li:last-child, li:nth-last-child(2):nth-child(odd) { border-bottom: 0; }
  li div { display: flex; flex-direction: column; min-width: 0; }
  li span { color: var(--ink-strong); font-size: 13px; line-height: 1.4; }
  small { color: var(--ink-mute); font-size: var(--fs-caption); line-height: 1.4; }
  /* In a short window every permission still fits without scrolling. */
  @media (max-height: 640px) { li { min-height: 34px; padding: 4px 0; } }
</style>
