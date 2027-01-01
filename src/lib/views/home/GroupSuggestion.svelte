<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import type { InstalledApp } from '../../appMappings';
  import { formatIpcError } from '../../errors';
  import {
    addLabel, createSuggestedGroups, groupExample, groupNames, hasOwnGroups, OFFER_MS, offerExpired, offerTitle, removeSuggestedGroups, startsIn, suggestGroups,
    type GroupSuggestionUsage, type SuggestedGroup, type SuggestedPlace,
  } from '../../groupSuggestion';
  import { contextsStore, loadContexts } from '../../contextsStore.svelte';
  import { unfold } from '../../motion';
  import { currentTab, goTab, phone, phoneAppLabel } from '../../phone/phone.svelte';
  import { loadSettingsSnapshot, saveSetting } from '../../settings';
  import { appStore } from '../../stores';
  import { invoke, listen } from '../../tauri';
  import AppIcon from '../../components/AppIcon.svelte';
  import Icon from '../../components/Icon.svelte';
  import Notice from '../../components/Notice.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import { dictation, followDictation } from './dictationPhase.svelte';
  import { formatAppLabel } from './helpers';

  /** Offers ready-made context groups once, for the apps someone really dictates into. */
  let { blocked, installedApps, showing = $bindable(false) }: {
    /** Something on Home needs attention first. */
    blocked: boolean;
    /** Null until they are known, since apps are recognized by name. */
    installedApps: InstalledApp[] | null;
    showing?: boolean;
  } = $props();

  const NOTICE_MS = 8000;
  const RETRY_MS = 800;
  const PLACES_SHOWN = 2;

  /** There may be something to offer. It is checked once everything about the moment is right. */
  let due = $state(false);
  /** It may only come up while another app has the focus. */
  let behind = false;
  let tone = $state('casual');
  let groups = $state.raw<SuggestedGroup[]>([]);
  /** Groups the person just added here, and can still take back. */
  let added = $state.raw<{ groups: SuggestedGroup[]; ids: number[] } | null>(null);
  let declined = $state(false);
  let notice = $state('');
  let busy = $state(false);
  let error = $state('');
  let card = $state<HTMLElement | null>(null);
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  let retryTimer: ReturnType<typeof setTimeout> | undefined;
  let endTimer: ReturnType<typeof setTimeout> | undefined;
  let gone = false;
  let seq = 0;

  const atHome = $derived(currentTab() === 'home');
  const offering = $derived(groups.length > 0 && !declined && !hasOwnGroups() && !appStore.legacyFeaturesEnabled);
  const visible = $derived(atHome && (added !== null || (offering && !blocked)));
  $effect(() => { showing = visible; });

  /** Ends the offer without a word. If this fails, the next look ends it again. */
  const finish = () => invoke('save_setting', { key: 'group_suggestion_done', value: true }).catch(() => {});

  const ready = $derived(installedApps !== null && !blocked && atHome && dictation.phase === 'ready');

  /**
   * Looks again. Only called when a new card cannot move the list from under a pointer: as Home
   * opens, when the window comes back, or while another app has the focus. An open card stays as it
   * is, or leaves if it got an answer on another device or its time is over.
   */
  function look(whileAway = false) {
    clearTimeout(retryTimer);
    behind = whileAway;
    if (groups.length > 0) void check();
    else due = true;
  }
  $effect(() => {
    if (!due || !ready) return;
    due = false;
    untrack(() => void check());
  });

  /** Whether the offer may still be made, by what is stored right now. */
  async function eligible(): Promise<{ usage: GroupSuggestionUsage; tone: string } | null> {
    const [settings] = await Promise.all([loadSettingsSnapshot(), loadContexts()]);
    // Last, because it says whether someone is dictating.
    const usage = await invoke<GroupSuggestionUsage | null>('get_group_suggestion_usage');
    if (!usage || !settings || usage.had_groups || settings.group_suggestion_done || appStore.legacyFeaturesEnabled) return null;
    if (offerExpired(settings.group_suggestion_shown_at)) {
      void finish();
      return null;
    }
    // A group has its own cleanup level, so it would turn cleanup on for someone who chose Off or Basic.
    const everywhere = contextsStore.contexts.find((context) => context.is_everywhere);
    const cleanup = everywhere?.cleanup_intensity ?? settings.cleanup_intensity ?? 'medium';
    if (settings.cleanup_enabled === false || ['none', 'rules'].includes(cleanup)) return null;
    return { usage, tone: everywhere?.tone ?? settings.default_tone ?? 'casual' };
  }

  async function check(tries = 5) {
    if (added || declined || busy) return;
    const mine = ++seq;
    try {
      const found = await eligible();
      if (mine !== seq || added || declined || busy) return;
      if (!found) { groups = []; return; }
      if (groups.length > 0) return;
      // Something changed while this was read. It comes back once the moment is right again.
      if (!ready || !installedApps) { due = true; return; }
      if (behind && document.hasFocus()) return;
      if (found.usage.dictating) {
        // A dictation is stored a moment before it is over.
        behind = true;
        if (tries > 0) retryTimer = setTimeout(() => { if (ready) void check(tries - 1); }, RETRY_MS);
        return;
      }
      const apps = installedApps;
      tone = found.tone;
      groups = suggestGroups(found.usage.places, tone, (exe) => (phone.on ? phoneAppLabel(exe, apps) : formatAppLabel(exe, apps)));
      if (groups.length > 0) void markShown();
    } catch (reason) {
      console.error('group suggestion failed:', reason);
    }
  }

  async function markShown() {
    try {
      let shown = await invoke<string | null>('get_setting', { key: 'group_suggestion_shown_at' });
      if (!shown) {
        shown = new Date().toISOString();
        await invoke('save_setting', { key: 'group_suggestion_shown_at', value: shown });
      }
      if (gone) return;
      // A card that stays open leaves on time too.
      clearTimeout(endTimer);
      endTimer = setTimeout(look, Date.parse(shown) + OFFER_MS - Date.now());
    } catch { /* The next visit tries again. */ }
  }

  // Tabs on the phone stay in place, so coming back to Home counts as opening it.
  let seeing = false;
  let wasHome = untrack(() => atHome);
  $effect(() => {
    const home = atHome;
    untrack(() => {
      if (home === wasHome) return;
      wasHome = home;
      if (home) return look();
      due = false;
      // They may look at the new groups and still take them back.
      if (!seeing) added = null;
      seeing = false;
      hideNotice();
    });
  });

  onMount(() => {
    followDictation();
    look();
    const visibility = () => { if (!document.hidden && atHome) look(); };
    document.addEventListener('visibilitychange', visibility);
    let mounted = true;
    const stops: (() => void)[] = [];
    const on = (event: string, heard: () => void) => void listen(event, heard)
      .then((stop) => { if (mounted) stops.push(stop); else stop(); }).catch(() => {});
    on('verenu:transcribed', () => { if (groups.length > 0 || (atHome && !document.hasFocus())) look(true); });
    on('verenu:sync-data-changed', () => { if (groups.length > 0) look(); });
    return () => {
      mounted = false;
      gone = true;
      seq++;
      stops.forEach((stop) => stop());
      document.removeEventListener('visibilitychange', visibility);
      clearTimeout(noticeTimer);
      clearTimeout(retryTimer);
      clearTimeout(endTimer);
    };
  });

  function say(text: string) {
    clearTimeout(noticeTimer);
    notice = text;
    noticeTimer = setTimeout(hideNotice, NOTICE_MS);
  }
  function hideNotice() {
    clearTimeout(noticeTimer);
    notice = '';
  }

  /** The card is about to leave with the button that was pressed, so the keyboard goes on from its place. */
  function keepPlace() {
    const place = card?.parentElement;
    if (!place || !card?.contains(document.activeElement)) return;
    place.tabIndex = -1;
    place.focus({ preventScroll: true });
  }
  async function focusCard() {
    await tick();
    card?.focus({ preventScroll: true });
  }

  async function add() {
    if (busy) return;
    busy = true;
    error = '';
    try {
      const wanted = groups;
      // Another device may have answered, or the week may be over, while the card was open.
      const ids = (await eligible()) ? await createSuggestedGroups(wanted) : null;
      if (ids) void finish();
      if (ids) added = { groups: wanted, ids };
      else {
        keepPlace();
        say('No groups added. This offer has ended.');
      }
      groups = [];
      if (ids) await focusCard();
    } catch (reason) {
      error = formatIpcError(reason, 'Could not add these groups');
    } finally {
      busy = false;
    }
  }

  async function undoAdd() {
    if (busy || !added) return;
    busy = true;
    error = '';
    try {
      const { groups: gone, ids } = added;
      await removeSuggestedGroups(ids);
      keepPlace();
      added = null;
      say(`${groupNames(gone)} removed.`);
    } catch (reason) {
      error = formatIpcError(reason, 'Could not remove these groups');
    } finally {
      busy = false;
    }
  }

  function dismissAdded() {
    keepPlace();
    added = null;
    error = '';
  }

  async function decline() {
    if (busy) return;
    keepPlace();
    declined = true;
    error = '';
    say(phone.on ? 'No groups added. New group is under Groups.' : 'No groups added. The + beside Context groups has them.');
    await saveSetting('group_suggestion_done', true).catch(() => {});
  }

  async function undoDecline() {
    hideNotice();
    await saveSetting('group_suggestion_done', false).catch(() => {});
    // The week may have ended meanwhile.
    if (!(await eligible().catch(() => null))) groups = [];
    declined = false;
    await focusCard();
  }

  function leaveOut(group: SuggestedGroup) {
    groups = groups.filter((item) => item !== group);
    void focusCard();
  }
</script>

{#snippet where(places: SuggestedPlace[], size: number)}
  {#each places.slice(0, PLACES_SHOWN) as place (place.key)}
    <span class="place">{#if place.kind === 'app'}<AppIcon exe={place.exe} label={place.label} {size} />{:else}<SiteIcon domain={place.domain} {size} savedOnly />{/if}<span>{place.label}</span></span>
  {/each}
  {#if places.length > PLACES_SHOWN}<span class="place" title={places.slice(PLACES_SHOWN).map(({ label }) => label).join(', ')}>and {places.length - PLACES_SHOWN} more</span>{/if}
{/snippet}

{#if visible}
  <section bind:this={card} class={['suggestion', phone.on ? 'ph-note' : 'ui-card']} class:done={added} tabindex="-1" aria-labelledby="group-suggestion-title" transition:unfold>
    {#if added}
      <div class="added">
        {#if !phone.on}<Icon name="check" size={16} stroke={2.25} />{/if}
        <p role="status"><b id="group-suggestion-title">{groupNames(added.groups)} added.</b> {startsIn(added.groups)}</p>
        {#if !phone.on}
          <button type="button" class="btn-quiet btn-compact" disabled={busy} onclick={undoAdd}><Icon name="undo" size={14} />Undo</button>
          <button type="button" class="icon-btn" aria-label="Dismiss" onclick={dismissAdded}><Icon name="close" size={14} /></button>
        {/if}
      </div>
      {#if error}<p class="problem" role="alert">{error}</p>{/if}
      {#if phone.on}
        <div class="ph-note-actions">
          <button type="button" class="ph-btn main" onclick={() => { seeing = true; goTab('contexts'); }}>See groups</button>
          <button type="button" class="ph-btn" disabled={busy} onclick={undoAdd}>Undo</button>
        </div>
      {/if}
    {:else}
      <h2 id="group-suggestion-title">{offerTitle(groups)}</h2>
      {#each groups as group (group.template.id)}
        {@const example = groupExample(group.template, tone)}
        <div class="group" role="group" aria-label={group.template.name}>
          <div class="who">
            <b><Icon name={group.template.icon} size={phone.on ? 20 : 16} />{group.template.name}</b>
            <div class="places">{@render where(group.places, phone.on ? 20 : 16)}</div>
          </div>
          <dl>
            <div class="now"><dt>Now</dt><dd>{example.now}</dd></div>
            <div><dt>{group.template.name}</dt><dd>{example.then}</dd></div>
          </dl>
          {#if groups.length > 1}
            <button type="button" class={['leave-out', phone.on ? 'ph-icon-btn' : 'icon-btn']} disabled={busy} aria-label={`Leave out ${group.template.name}`} title={`Leave out ${group.template.name}`} onclick={() => leaveOut(group)}><Icon name="close" size={phone.on ? 18 : 14} /></button>
          {/if}
        </div>
      {/each}
      {#if error}<p class="problem" role="alert">{error}</p>{/if}
      {#if phone.on}
        <p class="rest">Other apps stay as they are.</p>
        <div class="ph-note-actions">
          <button type="button" class="ph-btn main" disabled={busy} onclick={add}>{busy ? 'Adding…' : addLabel(groups)}</button>
          <button type="button" class="ph-btn" disabled={busy} onclick={decline}>No thanks</button>
        </div>
      {:else}
        <div class="foot">
          <p class="rest">Other apps stay as they are.</p>
          <button type="button" class="btn-quiet" disabled={busy} onclick={decline}>No thanks</button>
          <button type="button" class="btn-primary" disabled={busy} onclick={add}>{busy ? 'Adding…' : addLabel(groups)}</button>
        </div>
      {/if}
    {/if}
  </section>
{/if}

{#if notice}<Notice text={notice} onundo={declined ? undoDecline : undefined} onclose={hideNotice} />{/if}

<style>
  .suggestion:focus { outline: 0; }
  .suggestion:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  h2 { margin: 0; color: var(--ink); font-size: var(--fs-lead); font-weight: 600; line-height: 1.35; text-wrap: balance; }
  b { color: var(--ink); font-weight: 600; }
  dl, dd, .foot p, .added p { margin: 0; }
  dd { overflow-wrap: anywhere; white-space: pre-line; }
  .who b, .place { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .place > span { min-width: 0; overflow-wrap: anywhere; }
  .who b :global(svg) { flex: none; color: var(--ink-mute); }
  .rest, .place { color: var(--ink-mute); }
  .problem { margin: 12px 0 0; color: var(--danger); font-size: var(--fs-small); line-height: 1.5; }

  .ui-card { padding: 18px 20px 16px; }
  .ui-card.done { padding: 10px 10px 10px 16px; }
  .ui-card .group { display: grid; grid-template-columns: 148px minmax(0, 1fr) 24px; gap: 8px 16px; padding: 14px 0; border-bottom: 1px solid var(--line-soft); }
  .ui-card :is(.who, .places) { display: flex; flex-direction: column; gap: 6px; line-height: 20px; }
  .ui-card .who b { font-size: var(--fs-body); }
  .ui-card .place { font-size: var(--fs-small); }
  .ui-card dl { display: grid; gap: 4px; font-size: var(--fs-body); line-height: 20px; }
  .ui-card dl > div { display: grid; grid-template-columns: 58px minmax(0, 1fr); gap: 10px; }
  .ui-card dt { color: var(--ink-mute); font-size: var(--fs-small); }
  .ui-card dd { color: var(--ink); }
  .ui-card .now dd { color: var(--ink-mute); }
  .ui-card .leave-out { width: 24px; height: 24px; }
  .foot, .added { display: flex; align-items: center; gap: 8px; }
  .foot { margin-top: 14px; }
  .foot p, .added p { flex: 1; min-width: 0; }
  .foot p { font-size: var(--fs-small); }
  .ui-card .added { color: var(--ink-soft); font-size: var(--fs-body); line-height: 1.45; }
  .ui-card .added > :global(svg) { flex: none; color: var(--success); }

  .ph-note.suggestion { margin: 0; }
  .ph-note h2 { margin-bottom: 14px; font-size: 20px; letter-spacing: -0.015em; line-height: 1.3; }
  .ph-note .group { position: relative; }
  .ph-note .group + .group { margin-top: 14px; padding-top: 14px; border-top: 1px solid var(--s3); }
  .ph-note .who { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; min-height: 28px; }
  .ph-note .who:not(:last-child) { padding-right: 36px; }
  .ph-note .places { display: flex; flex-wrap: wrap; gap: 4px 12px; font-size: 14px; }
  .ph-note dt { position: absolute; overflow: hidden; width: 1px; height: 1px; clip-path: inset(50%); white-space: nowrap; }
  .ph-note dl > div { margin-top: 8px; }
  .ph-note .now { color: var(--ink-mute); font-size: 14px; }
  .ph-note .now dt { position: static; display: inline; width: auto; height: auto; clip-path: none; }
  .ph-note .now dt::after { content: ': '; }
  .ph-note .now dd { display: inline; }
  .ph-note .leave-out { position: absolute; top: -10px; right: 0; }
  .ph-note .group + .group .leave-out { top: 4px; }
  .ph-note .rest { margin: 16px 0 12px; font-size: 14px; }
  .ph-note .added { margin-bottom: 14px; }

  @media (max-width: 720px) {
    .ui-card .group { grid-template-columns: minmax(0, 1fr) 24px; }
    .ui-card dl { grid-row: 2; grid-column: 1 / -1; }
  }
</style>
