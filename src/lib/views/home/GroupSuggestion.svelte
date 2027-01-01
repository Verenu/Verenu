<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { formatIpcError } from '../../errors';
  import {
    addLabel, createSuggestedGroups, groupExample, groupNames, placeNames, hasOwnGroups, OFFER_MS, offerExpired, offerTitle, removeSuggestedGroups, startsIn, suggestGroups,
    type GroupSuggestionUsage, type SuggestedGroup,
  } from '../../groupSuggestion';
  import { contextsStore, loadContexts } from '../../contextsStore.svelte';
  import { joinNames } from '../../contextTargets';
  import { unfold } from '../../motion';
  import { currentTab, goTab, phone } from '../../phone/phone.svelte';
  import { loadSettingsSnapshot, saveSetting } from '../../settings';
  import { appStore } from '../../stores';
  import { invoke, listen } from '../../tauri';
  import AppIcon from '../../components/AppIcon.svelte';
  import Icon from '../../components/Icon.svelte';
  import Notice from '../../components/Notice.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import { dictation, followDictation } from './dictationPhase.svelte';
  import { clear, come } from './heroMotion';

  /** Offers ready-made context groups once, for the apps someone really dictates into. */
  let { blocked, showing = $bindable(false), looked = $bindable(false) }: {
    /** Something on Home needs attention first. */
    blocked: boolean;
    /** The offer is on screen. */
    showing?: boolean;
    /** Whether there is an offer is known. */
    looked?: boolean;
  } = $props();

  const NOTICE_MS = 8000;
  const RETRY_MS = 800;
  const LOGO = $derived(phone.on ? 36 : 32);

  /** There may be something to offer. It is checked once everything about the moment is right. */
  let due = $state(false);
  /** It may only come up while another app has the focus. */
  let behind = false;
  let tone = $state('casual');
  let groups = $state.raw<SuggestedGroup[]>([]);
  /** Kinds they unchecked. */
  let skipped = $state.raw<string[]>([]);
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
  const chosen = $derived(groups.filter(({ template }) => !skipped.includes(template.id)));
  const visible = $derived(atHome && offering && !blocked && !added);
  $effect(() => { showing = visible; });

  /** Ends the offer without a word. If this fails, the next look ends it again. */
  const finish = () => invoke('save_setting', { key: 'group_suggestion_done', value: true }).catch(() => {});

  const ready = $derived(!blocked && atHome && dictation.phase === 'ready');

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
      if (!ready) { due = true; return; }
      if (behind && document.hasFocus()) return;
      if (found.usage.dictating) {
        // A dictation is stored a moment before it is over.
        behind = true;
        if (tries > 0) retryTimer = setTimeout(() => { if (ready) void check(tries - 1); }, RETRY_MS);
        return;
      }
      tone = found.tone;
      groups = suggestGroups(found.usage.places, tone);
      skipped = [];
      if (groups.length > 0) void markShown();
    } catch (reason) {
      console.error('group suggestion failed:', reason);
    } finally {
      if (mine === seq && !due) looked = true;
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
    if (busy || chosen.length === 0) return;
    busy = true;
    error = '';
    try {
      const wanted = chosen;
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

  const toggle = (id: string, on: boolean) => { skipped = on ? skipped.filter((item) => item !== id) : [...skipped, id]; };

  /** In a window the card takes the place of the shortcut, and becomes it again. */
  const enter = (node: HTMLElement) => (phone.on ? unfold(node) : come(node));
  const leave = (node: HTMLElement) => (phone.on ? unfold(node) : clear(node));
</script>

{#if added && atHome}
  <section bind:this={card} class={['suggestion done', phone.on ? 'ph-note' : 'ui-card']} tabindex="-1" aria-labelledby="group-suggestion-title" transition:unfold>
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
  </section>
{:else if visible}
  <section bind:this={card} class={['suggestion', phone.on ? 'ph-note' : 'ui-card']} tabindex="-1" aria-labelledby="group-suggestion-title" in:enter out:leave>
    <h2 id="group-suggestion-title">{offerTitle(groups)}</h2>
    <div class="groups" style:--columns={groups.length === 4 ? 2 : groups.length}>
      {#each groups as { template, places } (template.id)}
        {@const example = groupExample(template, tone)}
        {@const names = placeNames(places)}
        {@const [place] = places}
        {@const on = !skipped.includes(template.id)}
        <div class="group" class:off={!on} role="group" aria-label={template.name}>
          <svelte:element this={groups.length > 1 ? 'label' : 'div'} class="who">
            {#if place.kind === 'app'}<AppIcon exe={place.exe} label={place.label} size={LOGO} />{:else}<SiteIcon domain={place.domain} size={LOGO} savedOnly />{/if}
            <span class="name"><b>{template.name}</b><span title={names.length > 1 ? names.join(', ') : undefined}>{joinNames(names, groups.length === 3 ? 2 : 3)}</span></span>
            {#if groups.length > 1}
              <input type="checkbox" checked={on} disabled={busy} aria-label={`Add ${template.name}`} onchange={(event) => toggle(template.id, event.currentTarget.checked)} />
              <span class="box" aria-hidden="true"><Icon name="check" size={13} stroke={3} /></span>
            {/if}
          </svelte:element>
          <p class="now">Now: {example.now}</p>
          <p class="then"><span class="sr">{`With ${template.name}: `}</span>{example.then}</p>
        </div>
      {/each}
    </div>
    {#if error}<p class="problem" role="alert">{error}</p>{/if}
    <div class={phone.on ? 'ph-note-actions' : 'foot'}>
      {#if !phone.on}<button type="button" class="btn-quiet" disabled={busy} onclick={decline}>No thanks</button>{/if}
      <button type="button" class={phone.on ? 'ph-btn main' : 'btn-primary'} disabled={busy || chosen.length === 0} onclick={add}>{busy ? 'Adding…' : addLabel(chosen, groups.length)}</button>
      {#if phone.on}<button type="button" class="ph-btn" disabled={busy} onclick={decline}>No thanks</button>{/if}
    </div>
  </section>
{/if}

{#if notice}<Notice text={notice} onundo={declined ? undoDecline : undefined} onclose={hideNotice} />{/if}

<style>
  .suggestion:focus { outline: 0; }
  .suggestion:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  h2 { margin: 0; color: var(--ink); font-size: var(--fs-heading); font-weight: 600; letter-spacing: -0.01em; line-height: 1.35; text-wrap: balance; }
  b { color: var(--ink); font-weight: 600; }
  p { margin: 0; }
  .problem { margin-top: 12px; color: var(--danger); font-size: var(--fs-small); line-height: 1.5; }
  .sr { position: absolute; overflow: hidden; width: 1px; height: 1px; clip-path: inset(50%); white-space: nowrap; }

  /* Each kind in a column of its own. */
  .groups { display: grid; grid-template-columns: repeat(var(--columns), minmax(0, 1fr)); gap: 32px 40px; margin-top: 20px; }
  .group { min-width: 0; }
  .who { position: relative; display: flex; align-items: center; gap: 12px; min-width: 0; }
  label.who { cursor: pointer; }
  .name { display: grid; flex: 1; min-width: 0; line-height: 18px; }
  .name b { font-size: var(--fs-lead); }
  .name span { overflow: hidden; color: var(--ink-mute); font-size: var(--fs-small); text-overflow: ellipsis; white-space: nowrap; }
  .now, .then { overflow-wrap: anywhere; }
  .now { margin-top: 14px; color: var(--ink-mute); font-size: var(--fs-small); line-height: 18px; }
  .then { margin-top: 8px; color: var(--ink); font-size: var(--fs-body); line-height: 20px; white-space: pre-line; }
  .who > :global(:first-child), .now, .then, .name { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .off :is(.now, .then, .name), .off .who > :global(:first-child) { opacity: .45; }

  input { position: absolute; inset: 0; width: 100%; height: 100%; margin: 0; cursor: pointer; opacity: 0; }
  .box { display: grid; flex: none; place-items: center; width: 18px; height: 18px; border: 1px solid var(--line-strong); border-radius: 5px; background: var(--paper); color: transparent; }
  input:checked + .box { border-color: var(--ink); background: var(--ink); color: var(--paper); }
  input:focus-visible + .box { outline: 2px solid var(--focus); outline-offset: 2px; }

  .ui-card { padding: 22px 24px 20px; }
  .ui-card.done { padding: 10px 10px 10px 16px; }
  .ui-card.done:not(:first-child) { margin-top: 8px; }
  .foot, .added { display: flex; align-items: center; gap: 8px; }
  .foot { justify-content: flex-end; margin-top: 20px; }
  .added p { flex: 1; min-width: 0; }
  .ui-card .added { color: var(--ink-soft); font-size: var(--fs-body); line-height: 1.45; }
  .ui-card .added > :global(svg) { flex: none; color: var(--success); }

  .ph-note.suggestion { margin: 0; }
  .ph-note h2 { font-size: 20px; letter-spacing: -0.015em; line-height: 1.3; }
  .ph-note .groups { --columns: 1 !important; gap: 28px; margin: 18px 0 22px; }
  .ph-note .who { min-height: 44px; }
  .ph-note .name { line-height: 21px; }
  .ph-note .name b { font-size: 17px; }
  .ph-note .name span, .ph-note .now { font-size: 14px; line-height: 20px; }
  .ph-note .now { margin-top: 10px; }
  .ph-note .then { font-size: 16px; line-height: 23px; }
  .ph-note .box { width: 24px; height: 24px; border-radius: 7px; }
  .ph-note .added { margin-bottom: 14px; }

  @media (max-width: 720px) {
    .groups { --columns: 1 !important; }
  }
</style>
