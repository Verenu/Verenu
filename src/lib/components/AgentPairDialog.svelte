<script lang="ts">
  import ApprovalDialog from './ApprovalDialog.svelte';
  import Toggle from './Toggle.svelte';

  let { busy, code, persistent = false, ondeny, onapprove }: {
    busy: boolean;
    code: string;
    persistent?: boolean;
    ondeny: () => void;
    onapprove: (scopes: string[]) => void;
  } = $props();

  let selected = $state<string[]>(['metadata']);
  const permissions: { id: string; label: string; note?: string }[] = [
    { id: 'metadata', label: 'Read settings, Contexts, and library', note: 'Also when and in which app you dictated, not the words.' },
    { id: 'history_text', label: 'Read dictation text' },
    { id: 'settings_write', label: 'Change settings' },
    { id: 'context_write', label: 'Change Contexts' },
    { id: 'library_write', label: 'Change vocabulary and snippets' },
    { id: 'destructive', label: 'Delete entries and other data', note: 'Only where it can also make changes.' },
    { id: 'diagnostics', label: 'Read diagnostics' },
    { id: 'provider_calls', label: 'Test prompts with providers', note: 'Your provider may charge for these.' },
    { id: 'credentials', label: 'Replace or delete credentials' },
    { id: 'integrations', label: 'Manage sync and integrations' },
  ];

  function choose(id: string, on: boolean) {
    selected = on ? [...selected, id] : selected.filter((other) => other !== id);
  }
</script>

<ApprovalDialog
  width={680}
  title="Allow agent access?"
  asker="An agent on this computer is asking, not Verenu itself."
  {code}
  duration={persistent
    ? 'This is long-term access. It lasts until you revoke it in Settings, Privacy. Anyone with the agent\'s token can use it.'
    : 'Access ends after one hour or when Verenu quits.'}
  {busy}
  denyLabel="Deny agent access"
  {ondeny}
>
  <h3 id="agent-can">What it can do</h3>
  <ul aria-labelledby="agent-can">
    {#each permissions as permission (permission.id)}
      <li>
        <div><span>{permission.label}</span>{#if permission.note}<small>{permission.note}</small>{/if}</div>
        <Toggle checked={selected.includes(permission.id)} label={permission.label} disabled={busy} onchange={(on) => choose(permission.id, on)} />
      </li>
    {/each}
  </ul>
  {#snippet allow()}
    <button type="button" class="btn-ghost" disabled={busy} onclick={() => onapprove(permissions.map(({ id }) => id))}>Allow all</button>
    <button type="button" class="btn-ghost" disabled={busy} onclick={() => onapprove(selected)}>Allow selected</button>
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
