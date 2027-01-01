<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { invoke } from '../../tauri';
  import { formatIpcError } from '../../errors';
  import { icons } from '../../icons';
  import { githubState, refreshGithub, setGithubUsername } from '../../githubStore.svelte';
  import githubLight from '../../../assets/integrations/github-light.svg';
  import githubDark from '../../../assets/integrations/github-dark.svg';
  import { phone } from '../../phone/phone.svelte';
  import GithubStrip from './GithubStrip.svelte';
  import IntegrationConfirmDialog from './IntegrationConfirmDialog.svelte';
  import IntegrationMenu from './IntegrationMenu.svelte';
  import IntegrationRow, { type IntegrationProblem, type IntegrationState } from './IntegrationRow.svelte';
  import SetupToggle from './SetupToggle.svelte';
  import { timeAgo } from './t3SkillNames';

  type Suggestion = { username: string; source: 'github_cli' | 'git_config' };

  let suggestion = $state<Suggestion | null>(null);
  let draft = $state('');
  let editing = $state(false);
  let saving = $state(false);
  let error = $state('');
  let now = $state(Date.now());
  let confirmDisconnect = $state<string | null>(null);
  let alive = true;

  const connected = $derived(!!githubState.username);
  const status = $derived.by((): IntegrationState | null => {
    if (!connected) return null;
    const meta = githubState.snapshot ? [`Updated ${timeAgo(githubState.snapshot.fetched_at, now)}`] : [];
    const tone = githubState.loading ? 'busy' : githubState.error ? 'bad' : githubState.snapshot?.warning ? 'warn' : 'ok';
    return { tone, text: `@${githubState.username}`, meta: githubState.loading ? ['Updating…'] : meta };
  });
  const problem = $derived.by((): IntegrationProblem | null => {
    if (!connected || editing || githubState.loading) return null;
    const action = { label: 'Try again', disabled: saving, onclick: () => void refreshGithub(true) };
    if (githubState.error) return { text: githubState.error, action };
    if (githubState.snapshot?.warning) return { text: 'Your contribution calendar was not available. Verenu counts public commits for now, so some work may be missing.', action };
    return null;
  });
  const menuItems = $derived([
    { label: 'Refresh now', icon: icons.refresh, disabled: saving || githubState.loading, onselect: () => { void refreshGithub(true); } },
    { label: 'Change account', icon: icons.pencil, disabled: saving, onselect: openForm },
    { label: 'Disconnect', icon: icons.unlink, danger: true, disabled: saving, onselect: () => { confirmDisconnect = githubState.username; } },
  ]);

  onMount(() => {
    alive = true;
    void refreshGithub();
    void invoke<Suggestion | null>('get_github_username_suggestion').then((value) => { if (alive) suggestion = value; }).catch(() => {});
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => { alive = false; clearInterval(timer); };
  });

  function openForm() {
    draft = githubState.username || suggestion?.username || '';
    editing = true;
    error = '';
    void tick().then(() => document.getElementById('github-username')?.focus());
  }

  function closeForm() {
    editing = false;
    error = '';
    void tick().then(focusRow);
  }

  function focusRow() {
    (document.getElementById('github-integration-menu') ?? document.getElementById('github-setup'))?.focus();
  }

  async function connect(event: SubmitEvent) {
    event.preventDefault();
    const username = draft.trim().replace(/^@/, '');
    if (!/^[a-z0-9](?:[a-z0-9-]{0,37}[a-z0-9])?$/i.test(username) || username.includes('--')) {
      error = 'That is not a GitHub username. Use letters, numbers, and single hyphens.';
      return;
    }
    saving = true;
    error = '';
    try {
      await setGithubUsername(username);
      if (alive && !githubState.error) closeForm();
      else if (alive) error = githubState.error;
    } catch (err) { if (alive) error = formatIpcError(err, 'Could not save your GitHub username.'); }
    finally { if (alive) saving = false; }
  }

  async function disconnect() {
    saving = true;
    error = '';
    try {
      await setGithubUsername('');
      if (alive) { draft = ''; editing = false; }
    } catch (err) { if (alive) error = formatIpcError(err, 'Could not disconnect GitHub.'); }
    finally { if (alive) { saving = false; confirmDisconnect = null; } }
  }
</script>

<IntegrationRow name="GitHub" label="GitHub integration" purpose="See your contributions next to your dictated words in Insights." target="github-integration" busy={githubState.loading} {status} {problem} action={(phone.on ? !connected && !editing : !connected || editing) && githubState.ready ? setup : undefined} menu={connected ? menuSnippet : undefined} details={connected && !editing ? details : undefined} view={editing ? 'form' : connected ? 'connected' : githubState.ready ? 'example' : ''}>
  {#snippet icon()}<img class="github-light" src={githubLight} alt="" /><img class="github-dark" src={githubDark} alt="" />{/snippet}

  {#if !phone.on && connected && !editing && githubState.snapshot}<GithubStrip snapshot={githubState.snapshot} />{/if}
  {#if !phone.on && !connected && !editing && githubState.ready}
    <dl class="int-facts example"><dt>Reads</dt><dd>Your public contribution calendar, without signing in</dd><dt>Shows</dt><dd>Small bars under your words in Insights, so you can compare the two</dd></dl>
  {/if}

  {#if editing}
    <form class="int-form" onsubmit={connect}>
      <label for="github-username">GitHub username</label>
      <div class="int-row">
        <input id="github-username" class="ui-input" bind:value={draft} maxlength="40" autocomplete="off" autocapitalize="none" spellcheck="false" disabled={saving} aria-invalid={!!error} aria-describedby="github-help" onkeydown={(event) => { if (event.key === 'Escape' && !saving) { event.preventDefault(); closeForm(); } }} oninput={() => { error = ''; }} />
        {#if phone.on}<button type="button" class="btn-ghost" disabled={saving} onclick={closeForm}>Cancel</button>{/if}
        <button type="submit" class="btn-primary" disabled={saving || !draft.trim()}>{saving ? 'Connecting…' : connected ? 'Save account' : 'Connect GitHub'}</button>
      </div>
      <p id="github-help" class="int-help">{suggestion && draft === suggestion.username ? `Found in your ${suggestion.source === 'github_cli' ? 'GitHub CLI' : 'Git settings'}. ` : ''}Verenu reads only what GitHub shows publicly, so you do not need to sign in.</p>
    </form>
  {/if}
  {#if error}<p class="int-error" role="alert">{error}</p>{/if}
</IntegrationRow>

{#snippet setup()}
  <SetupToggle id="github-setup" name="GitHub" open={editing} disabled={saving} onclick={() => (editing ? closeForm() : openForm())} />
{/snippet}
{#snippet menuSnippet()}<IntegrationMenu label="GitHub actions" triggerId="github-integration-menu" items={menuItems} />{/snippet}
{#snippet details()}
  <dl class="int-facts">
    <dt>Reads</dt><dd>{githubState.snapshot?.warning ? 'Your public commits' : 'Your public contribution calendar, without signing in'}</dd>
    <dt>Sends</dt><dd>Only your username, to GitHub. Your paired devices get it too, with the daily counts. Nothing from your dictations goes to GitHub.</dd>
  </dl>
{/snippet}

{#if confirmDisconnect !== null}
  <IntegrationConfirmDialog
    title={`Disconnect @${confirmDisconnect}?`}
    body="Verenu forgets this account and its saved contributions, here and on your paired devices. Insights stops showing them until you connect again."
    confirmLabel={saving ? 'Disconnecting…' : 'Disconnect'}
    busy={saving}
    oncancel={() => (confirmDisconnect = null)}
    onconfirm={disconnect}
    restoreFocus={() => document.getElementById('github-integration-menu') ?? document.getElementById('github-setup')}
  />
{/if}

<style>
  .github-dark { display: none; }
  :global(:root[data-theme="dark"]) .github-light { display: none; }
  :global(:root[data-theme="dark"]) .github-dark { display: block; }
</style>
