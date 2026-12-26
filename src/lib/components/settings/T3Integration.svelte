<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { MOTION_MS, motionMs } from '../../motion';
  import { t3State, connectT3, updateT3 } from '../../t3Store.svelte';
  import { isAndroid } from '../../platform';
  import { icons } from '../../icons';
  import IntegrationRow, { type IntegrationProblem, type IntegrationState } from './IntegrationRow.svelte';
  import IntegrationMenu from './IntegrationMenu.svelte';
  import IntegrationConfirmDialog from './IntegrationConfirmDialog.svelte';
  import T3SkillsDialog from './T3SkillsDialog.svelte';
  import { isSkillExcluded, sortedSkillNames, timeAgo } from './t3SkillNames';
  import { dictionaryStatus } from './t3Dictionary';
  import t3Icon from '../../../assets/integrations/t3-code.svg';

  let draft = $state('');
  let editing = $state(false);
  let showSkills = $state(false);
  let confirmDisconnect = $state<string | null>(null);
  let pairingFailed = $state(false);
  let skillsButton = $state<HTMLButtonElement | null>(null);
  let now = $state(Date.now());

  const connection = $derived(t3State.status?.connection ?? null);
  const importedSkills = $derived(t3State.status?.skills ?? []);
  const skillNames = $derived(sortedSkillNames(importedSkills));
  const skillCount = $derived(skillNames.length);
  const activeCount = $derived(skillNames.filter((name) => !isSkillExcluded(connection?.excludedSkills, name)).length);
  const skillsText = $derived(`${activeCount === skillCount ? skillCount : `${activeCount} of ${skillCount}`} ${skillCount === 1 ? 'skill' : 'skills'}`);
  const expired = $derived(!!connection && connection.expiresAt * 1000 <= now);
  const dictionary = $derived(connection ? dictionaryStatus(connection, now) : null);
  const error = $derived(t3State.error || connection?.error || '');
  const updating = $derived(t3State.loading && !t3State.connecting);

  const problem = $derived.by((): (IntegrationProblem & { short: string; tone: 'warn' | 'bad' }) | null => {
    if (updating || editing) return null;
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
  const status = $derived.by((): IntegrationState | null => {
    if (isAndroid) return { tone: 'off', text: 'Pair from Verenu on Windows, macOS, or Linux' };
    if (!connection) return problem ? { tone: problem.tone, text: problem.short } : t3State.status ? null : { tone: 'busy', text: 'Checking…' };
    const meta = [...(skillCount ? [skillsText] : []), updating ? 'Updating…' : `Updated ${timeAgo(connection.fetchedAt, now)}`];
    if (problem) return { tone: problem.tone, text: problem.short, meta };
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
    pairingFailed = false;
    draft = '';
    void tick().then(() => document.getElementById('t3-pairing-link')?.focus());
  }

  function closeForm() {
    editing = false;
    draft = '';
    // A link that did not work says nothing about the pairing that still does.
    if (pairingFailed) t3State.error = '';
    void tick().then(() => (document.getElementById('t3-integration-menu') ?? document.getElementById('t3-setup'))?.focus());
  }

  function openDisconnect() {
    confirmDisconnect = `Verenu forgets this pairing${skillCount ? ` and the ${skillCount === 1 ? 'skill' : `${skillCount} skills`} it saved` : ''}. Spoken skill names stay plain words until you pair again.`;
  }

  async function disconnect() {
    await updateT3('disconnect_t3');
    confirmDisconnect = null;
  }

  async function connect(event: SubmitEvent) {
    event.preventDefault();
    const link = draft;
    draft = '';
    pairingFailed = false;
    if (await connectT3(link)) closeForm();
    else pairingFailed = true;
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
  action={isAndroid || editing ? undefined : connection ? (skillCount ? chooseSkills : undefined) : t3State.status ? setup : undefined}
  menu={connection ? actions : undefined}
  details={connection && !editing ? details : undefined}
>
  {#snippet icon()}<img src={t3Icon} alt="" />{/snippet}

  {#if editing}
    <form class="int-form" onsubmit={connect} aria-busy={t3State.connecting} transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
      <label for="t3-pairing-link">{connection ? 'New pairing link' : 'T3 Code pairing link'}</label>
      <div class="int-row">
        <input id="t3-pairing-link" class="ui-input" type="password" bind:value={draft} autocomplete="off" spellcheck="false" placeholder="Paste a fresh link" disabled={t3State.connecting} aria-describedby="t3-pairing-help" />
        <button type="submit" class="btn-primary" disabled={t3State.connecting || !draft.trim()}>{t3State.connecting ? 'Connecting…' : 'Connect T3 Code'}</button>
        <button type="button" class="btn-ghost" disabled={t3State.connecting} onclick={closeForm}>Cancel</button>
      </div>
      <p id="t3-pairing-help" class="int-help">In T3 Code, open Settings, Connections and create a link. Use localhost, a private LAN address, or an HTTPS address. Needs T3 Code {t3State.status?.minimumVersion ?? '0.46'} or newer. T3 Code also gets the words in your dictionary.{connection ? ' Your current pairing keeps working until the new one connects.' : ''}</p>
      {#if t3State.connecting}<p class="int-help" role="status">{t3State.notice || 'Connecting to T3 Code…'}</p>
      {:else if pairingFailed && t3State.error}<p class="int-error" role="alert">{t3State.error}</p>{/if}
    </form>
  {/if}
</IntegrationRow>

{#snippet setup()}<button id="t3-setup" type="button" class="btn-ghost btn-compact" aria-label="Set up T3 Code" onclick={openForm}>Set up</button>{/snippet}
{#snippet chooseSkills()}<button bind:this={skillsButton} type="button" class="btn-ghost btn-compact" aria-haspopup="dialog" onclick={() => (showSkills = true)}>Choose skills</button>{/snippet}
{#snippet actions()}<IntegrationMenu label="T3 Code actions" triggerId="t3-integration-menu" items={menuItems} />{/snippet}
{#snippet details()}
  <dl class="int-facts">
    <dt>Dictionary</dt><dd data-testid="t3-dictionary-status">{dictionary?.text}</dd>
    <dt>Paired with</dt><dd>{connection?.label}, T3 Code {connection?.version}</dd>
    <dt>{expired ? 'Expired' : 'Pairing ends'}</dt><dd>{new Date((connection?.expiresAt ?? 0) * 1000).toLocaleDateString([], { day: 'numeric', month: 'long', year: 'numeric' })}</dd>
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
