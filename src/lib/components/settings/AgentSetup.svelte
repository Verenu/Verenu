<script lang="ts">
  import { onDestroy } from 'svelte';
  import { AGENT_PROMPT } from '../../agentPrompt';
  import Disclosure from '../Disclosure.svelte';
  import Icon from '../Icon.svelte';
  import IntegrationRow from './IntegrationRow.svelte';

  let copied = $state(false);
  let failed = $state(false);
  let open = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function copy() {
    clearTimeout(timer);
    try {
      await navigator.clipboard.writeText(AGENT_PROMPT);
      failed = false;
      copied = true;
      timer = setTimeout(() => (copied = false), 4000);
    } catch {
      copied = false;
      failed = true;
      open = true;
    }
  }

  onDestroy(() => clearTimeout(timer));
</script>

<IntegrationRow name="Set up with your agent" label="Set up with your agent" purpose="One prompt for Claude Code, Codex or another agent on this computer." target="agent-setup">
  {#snippet icon()}<Icon name="terminal" size={22} stroke={1.6} />{/snippet}
  {#snippet action()}<button type="button" class="btn-ghost btn-compact" onclick={() => void copy()}><Icon name={copied ? 'check' : 'copy'} size={14} />{copied ? 'Copied' : 'Copy prompt'}</button>{/snippet}

  <p class="int-help said" role="status">{copied ? 'Now paste it into your agent.' : failed ? 'Could not copy. Select the text below instead.' : ''}</p>
  <div class="read"><Disclosure label="Read the prompt" id="agent-prompt" bind:open><p class="prompt">{AGENT_PROMPT}</p></Disclosure></div>
</IntegrationRow>

<style>
  .said:empty { display: none; }
  @container settings-panel (max-width: 440px) { .read :global(.disclosure-trigger) { min-height: 44px; } }
  .prompt { background: var(--paper-2); border-radius: var(--r-sm); color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.55; margin: 6px 0 2px; max-width: 72ch; overflow-wrap: anywhere; padding: 12px 14px; user-select: text; white-space: pre-line; }
</style>
