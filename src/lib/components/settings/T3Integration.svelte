<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { cancelT3Connect, connectT3, t3State, updateT3 } from '../../t3Store.svelte';
  import { formatLocal } from '../../localTime.svelte';
  import { isAndroid } from '../../platform';
  import { icons } from '../../icons';
  import IntegrationRow, { type IntegrationProblem, type IntegrationState } from './IntegrationRow.svelte';
  import IntegrationMenu from './IntegrationMenu.svelte';
  import IntegrationConfirmDialog from './IntegrationConfirmDialog.svelte';
  import SetupToggle from './SetupToggle.svelte';
  import T3SkillsDialog from './T3SkillsDialog.svelte';
  import { isSkillExcluded, sortedSkillNames, timeAgo } from './t3SkillNames';
  import { dictionaryStatus } from './t3Dictionary';
  import t3Icon from '../../../assets/integrations/t3-code.svg';

  let draft = $state('');
  let editing = $state(false);
  let showSkills = $state(false);
  let confirmDisconnect = $state<string | null>(null);
  let skillsButton = $state<HTMLButtonElement | null>(null);
  let now = $state(Date.now());

  const connection = $derived(t3State.status?.connection ?? null);
  const importedSkills = $derived(t3State.status?.skills ?? []);
  const skillNames = $derived(sortedSkillNames(importedSkills));
  const skillCount = $derived(skillNames.length);
  const activeSkills = $derived(skillNames.filter((name) => !isSkillExcluded(connection?.excludedSkills, name)));
  const activeCount = $derived(activeSkills.length);
  const SHOWN_SKILLS = 8;
  const skillsText = $derived(`${activeCount === skillCount ? skillCount : `${activeCount} of ${skillCount}`} ${skillCount === 1 ? 'skill' : 'skills'}`);
  const expired = $derived(!!connection && connection.expiresAt * 1000 <= now);
  const dictionary = $derived(connection ? dictionaryStatus(connection, now) : null);
  const error = $derived(t3State.error || connection?.error || '');
  const updating = $derived(t3State.loading && !t3State.connecting);

  /** What is wrong with the pairing in use, whether or not there is room to explain it. */
  const issue = $derived.by((): (IntegrationProblem & { short: string; tone: 'warn' | 'bad' }) | null => {
    const retry = { label: 'Try again', disabled: t3State.loading, onclick: pullNow };
    const repair = { label: 'Pair again', disabled: t3State.loading, onclick: openForm };
    const saved = skillCount ? ` Verenu keeps using the ${skillCount === 1 ? 'skill' : `${skillCount} skills`} it saved.` : '';
    if (!connection) return error ? { short: 'Could not check T3 Code', tone: 'bad', text: error, action: { ...retry, onclick: () => void updateT3() } } : null;
    if (expired) return { short: 'Pairing expired', tone: 'warn', text: `T3 Code pairings end after a while.${saved} Pair again to get new ones.`, action: repair };
    if (error) return { short: 'Could not update', tone: skillCount ? 'warn' : 'bad', text: `${error}${saved}`, action: retry };
    if (!skillCount) return { short: 'No skills yet', tone: 'warn', text: 'T3 Code did not share any skills. Turn on skills in T3 Code, then try again.', action: retry };
    // Terms over T3 Code's limit are only a fact, so they stay in the details.
    if (!connection.scopes?.includes('settings:write')) return { short: 'Dictionary not shared', tone: 'warn', text: dictionary?.text ?? '', action: repair };
    if (connection.dictionary?.error) return { short: 'Dictionary not shared', tone: 'warn', text: connection.dictionary.error, action: retry };
    return null;
  });
  // The form explains itself, and an update may be about to fix it.
  const problem = $derived(updating || editing ? null : issue);
  const status = $derived.by((): IntegrationState | null => {
    if (isAndroid) return { tone: 'off', text: 'Pair from Verenu on Windows, macOS, or Linux' };
    if (!connection) return problem ? { tone: problem.tone, text: problem.short } : t3State.status ? null : { tone: 'busy', text: 'Checking…' };
    const meta = [...(skillCount ? [skillsText] : []), updating ? 'Updating…' : `Updated ${timeAgo(connection.fetchedAt, now)}`];
    if (issue && !updating) return { tone: issue.tone, text: issue.short, meta };
    return { tone: updating ? 'busy' : 'ok', text: `Connected to ${connection.label}`, meta };
  });
  const menuItems = $derived([
    { label: 'Update skills now', icon: icons.refresh, disabled: t3State.loading, onselect: pullNow },
    { label: 'Pair again', icon: icons.key, disabled: t3State.loading, onselect: openForm },
    { label: 'Disconnect', icon: icons.unlink, danger: true, disabled: t3State.loading, onselect: openDisconnect },
  ]);

  onMount(() => {
    void updateT3();
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  function pullNow() {
    void updateT3('pull_t3_skills', { force: true });
  }

  function openForm() {
    editing = true;
    draft = '';
    void tick().then(() => document.getElementById('t3-pairing-link')?.focus());
  }

  function closeForm() {
    editing = false;
    draft = '';
    // A new link that did not work says nothing about the pairing already in use.
    t3State.error = '';
    void tick().then(() => (document.getElementById('t3-integration-menu') ?? document.getElementById('t3-setup'))?.focus());
  }

  function openDisconnect() {
    confirmDisconnect = `Verenu forgets this pairing${skillCount ? ` and the ${skillCount === 1 ? 'skill' : `${skillCount} skills`} it saved` : ''}. Spoken skill names stay plain words until you pair again.`;
  }

  async function disconnect() {
    await updateT3('disconnect_t3');
    confirmDisconnect = null;
  }

  /** T3 Code normally answers at once. After this long, say what to check instead of only waiting. */
  const SLOW_MS = 6_000;
  let slow = $state(false);
  let cancelled = false;

  async function connect(event: SubmitEvent) {
    event.preventDefault();
    slow = cancelled = false;
    const timer = setTimeout(() => (slow = true), SLOW_MS);
    const ok = await connectT3(draft);
    clearTimeout(timer);
    // The link stays in view while it is in use. It works once, so a failed one is of no more use.
    draft = '';
    if (ok || cancelled) closeForm();
    if (ok) pullNow();
  }

  function cancel() {
    if (!t3State.connecting) return closeForm();
    cancelled = true;
    cancelT3Connect();
  }
</script>

<IntegrationRow
  name="T3 Code"
  label="T3 Code integration"
  purpose="Say a skill's name and Verenu writes the exact $skill-name."
  target="t3-integration"
  busy={t3State.loading || t3State.connecting}
  {status}
  {problem}
  action={isAndroid ? undefined : connection && !editing ? (skillCount ? chooseSkills : undefined) : t3State.status ? setup : undefined}
  view={editing ? 'form' : connection ? 'connected' : t3State.status ? 'example' : ''}
  menu={connection ? actions : undefined}
  details={connection && !editing ? details : undefined}
>
  {#snippet icon()}<img src={t3Icon} alt="" />{/snippet}

  {#if !isAndroid && !editing && activeSkills.length}
    <p class="skills"><span>Skills you can say</span>{#each activeSkills.slice(0, SHOWN_SKILLS) as name (name)}<code>${name}</code>{/each}{#if activeSkills.length > SHOWN_SKILLS}<span>and {activeSkills.length - SHOWN_SKILLS} more</span>{/if}</p>
  {:else if !isAndroid && !editing && t3State.status && !connection}
    <dl class="int-facts example"><dt>You say</dt><dd>use the fix bug skill</dd><dt>It types</dt><dd>use the <code>$fix-bug</code> skill</dd></dl>
  {/if}

  {#if editing}
    <form class="int-form" onsubmit={connect} aria-busy={t3State.connecting}>
      <label for="t3-pairing-link">{connection ? 'New pairing link' : 'T3 Code pairing link'}</label>
      <div class="int-row">
        <input id="t3-pairing-link" class="ui-input" type="password" bind:value={draft} autocomplete="off" spellcheck="false" placeholder="Paste a fresh link" onkeydown={(event) => { if (event.key === 'Escape') { event.preventDefault(); cancel(); } }} disabled={t3State.connecting} aria-describedby="t3-pairing-help" />
        <button type="submit" class="btn-primary" disabled={t3State.connecting || !draft.trim()}>{t3State.connecting ? 'Connecting…' : 'Connect T3 Code'}</button>
      </div>
      <p id="t3-pairing-help" class="int-help">In T3 Code, open Settings, Sharing & access and create a link, or run <code>t3 pair</code>. Use a localhost, private LAN, Tailscale, or HTTPS address. Needs T3 Code {t3State.status?.minimumVersion ?? '0.1.16'} or newer. T3 Code also gets the words in your dictionary.{connection && !expired ? ' Your current pairing keeps working until the new one connects.' : ''}</p>
      {#if t3State.connecting}<p class="int-help" role="status">{slow ? 'Still waiting for T3 Code. Check that it is running and that this computer can reach its address.' : 'Connecting to T3 Code…'}</p>
      {:else if t3State.error}<p class="int-error" role="alert">{t3State.error}</p>{/if}
    </form>
  {/if}
</IntegrationRow>

{#snippet setup()}<SetupToggle id="t3-setup" name="T3 Code" open={editing} onclick={() => (editing ? cancel() : openForm())} />{/snippet}
{#snippet chooseSkills()}<button bind:this={skillsButton} type="button" class="btn-ghost btn-compact" aria-haspopup="dialog" onclick={() => (showSkills = true)}>Choose skills</button>{/snippet}
{#snippet actions()}<IntegrationMenu label="T3 Code actions" triggerId="t3-integration-menu" items={menuItems} />{/snippet}
{#snippet details()}
  <dl class="int-facts">
    <dt>Dictionary</dt><dd data-testid="t3-dictionary-status">{dictionary?.text}</dd>
    <dt>Paired with</dt><dd>{connection?.label}, T3 Code {connection?.version}</dd>
    <dt>{expired ? 'Expired' : 'Pairing ends'}</dt><dd>{formatLocal((connection?.expiresAt ?? 0) * 1000, { day: 'numeric', month: 'long', year: 'numeric' })}</dd>
    <dt>Privacy</dt><dd>Your cleanup provider sees skill names, nothing else about them. The pairing is kept with your keys.</dd>
  </dl>
{/snippet}

{#if showSkills}
  <T3SkillsDialog
    skills={importedSkills}
    excluded={connection?.excludedSkills ?? []}
    busy={t3State.loading}
    onpull={pullNow}
    onclose={() => (showSkills = false)}
    restoreFocus={() => skillsButton}
  />
{/if}

{#if confirmDisconnect !== null}
  <IntegrationConfirmDialog
    title="Disconnect T3 Code?"
    body={confirmDisconnect}
    confirmLabel={t3State.loading ? 'Disconnecting…' : 'Disconnect'}
    busy={t3State.loading}
    oncancel={() => (confirmDisconnect = null)}
    onconfirm={disconnect}
    restoreFocus={() => document.getElementById('t3-integration-menu') ?? document.getElementById('t3-setup')}
  />
{/if}

<style>
  .skills { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin: 10px 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 22px; }
  .skills span:first-child { margin-right: 4px; }
  code { padding: 1px 6px; overflow-wrap: anywhere; border-radius: 5px; background: var(--paper-2); color: var(--ink-soft); font-family: var(--mono); font-size: var(--fs-caption); }
</style>
