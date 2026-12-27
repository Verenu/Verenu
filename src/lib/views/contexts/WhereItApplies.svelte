<script lang="ts">
  import { cubicOut } from 'svelte/easing';
  import { fly } from 'svelte/transition';
  import type { Context, ContextSubApp, ContextTarget, ContextWebsiteTarget } from '../../stores';
  import { appLabel, assignApp, assignSubApp, assignWebsite, contextsStore, removeApp, removeWebsite } from '../../contextsStore.svelte';
  import { overlapNotes } from '../../contextTargets';
  import { classifyIpcError } from '../../errors';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx } from '../../motion';
  import { portal } from '../../portal';
  import { isAndroid } from '../../platform';
  import AppIcon from '../../components/AppIcon.svelte';
  import Icon from '../../components/Icon.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import SubAppIcon from '../../components/SubAppIcon.svelte';
  import AddTargetsDialog from './AddTargetsDialog.svelte';
  import { haptic } from '../../phone/native';
  import { phone } from '../../phone/phone.svelte';
  import TargetChip from './TargetChip.svelte';
  import { appKey, siteKey, subAppKey, type TargetPick } from './TargetPicker.svelte';

  let { context, onerror }: { context: Context; onerror: (message: string) => void } = $props();

  const CHIP_LIMIT = 18;
  const PHRASE = { contains: 'contains', starts_with: 'starts with', equals: 'is' } as const;

  const apps = $derived(contextsStore.targets.filter((target) => target.context_id === context.id));
  const sites = $derived(contextsStore.websites.filter((site) => site.context_id === context.id));
  const subApps = $derived(isAndroid ? [] : contextsStore.subApps.filter((subApp) => subApp.context_id === context.id));
  const total = $derived(apps.length + sites.length + subApps.length);
  const picked = $derived(new Set([
    ...apps.map((target) => appKey(target.executable)), ...sites.map((site) => siteKey(site.domain)), ...subApps.map(subAppKey),
  ]));

  let showAll = $state(false);
  const cut = $derived(!showAll && total > CHIP_LIMIT + 2 ? CHIP_LIMIT : total);
  const shownApps = $derived(apps.slice(0, cut));
  const shownSites = $derived(sites.slice(0, Math.max(0, cut - apps.length)));
  const shownSubApps = $derived(subApps.slice(0, Math.max(0, cut - apps.length - sites.length)));
  const notes = $derived(overlapNotes(context.id, contextsStore, (exe) => appLabel(exe, contextsStore.targets.find((target) => target.executable === exe)?.app_name)));

  let adding = $state(false);
  let notice = $state<{ text: string; undo: () => Promise<unknown> } | null>(null);

  // Long enough to read and reach Undo. It waits while the Add dialog is open, which shows the same text.
  const NOTICE_MS = 8_000;
  $effect(() => {
    if (!notice || adding) return;
    const timer = setTimeout(() => { notice = null; }, NOTICE_MS);
    return () => clearTimeout(timer);
  });
  export function openAdd() { notice = null; adding = true; }

  const nameOf = (id: number) => contextsStore.contexts.find((item) => item.id === id)?.name ?? 'another group';

  async function attempt(work: () => Promise<void>) {
    try { await work(); } catch (error) { adding = false; onerror(classifyIpcError(error).message); }
  }

  const moved = (label: string, from: number, undo: () => Promise<unknown>) => { notice = { text: `Moved ${label} here from ${nameOf(from)}.`, undo }; };

  function add(pick: TargetPick) {
    void attempt(async () => {
      notice = null;
      const from = pick.kind === 'app' ? await assignApp(context.id, pick.app)
        : pick.kind === 'website' ? await assignWebsite(context.id, pick.domain)
          : await assignSubApp(pick.subApp, context.id);
      if (from === null) return;
      moved(pick.label, from, () => pick.kind === 'app' ? assignApp(from, pick.app)
        : pick.kind === 'website' ? assignWebsite(from, pick.domain) : assignSubApp({ ...pick.subApp, context_id: context.id }, from));
    });
  }

  const removed = (label: string, undo: () => Promise<unknown>) => { haptic('light'); notice = { text: `Removed ${label}.`, undo }; };
  function dropApp(target: ContextTarget) {
    const name = appLabel(target.executable, target.app_name);
    void attempt(async () => { await removeApp(target); removed(name, () => assignApp(context.id, { name, exe: target.executable, developer: target.developer })); });
  }
  /** The add list on a phone switches something on and off, so a second tap takes it out again. */
  function unpick(pick: TargetPick) {
    const app = pick.kind === 'app' ? apps.find((target) => appKey(target.executable) === pick.key) : undefined;
    const site = pick.kind === 'website' ? sites.find((item) => siteKey(item.domain) === pick.key) : undefined;
    if (app) dropApp(app);
    else if (site) dropSite(site);
  }
  function dropSite(site: ContextWebsiteTarget) {
    void attempt(async () => { await removeWebsite(site); removed(site.domain, () => assignWebsite(context.id, site.domain)); });
  }
  function dropSubApp(subApp: ContextSubApp) {
    void attempt(async () => { await assignSubApp(subApp, null); removed(subApp.label, () => assignSubApp({ ...subApp, context_id: null }, context.id)); });
  }
  function undo() {
    const action = notice?.undo;
    notice = null;
    if (action) void attempt(async () => { await action(); });
  }
</script>

<section class="where" aria-label="Where it applies">
    {#if phone.on}
      <h2 class="ph-section">Used in</h2>
      {#each apps as target (target.id)}
        {@const name = appLabel(target.executable, target.app_name)}
        <div class="ph-row still"><AppIcon exe={target.executable} label={name} size={32} /><span class="ph-row-label">{name}</span>
          <button type="button" class="ph-icon-btn" aria-label="Remove {name}" onclick={() => dropApp(target)}><Icon name="close" size={20} /></button></div>
      {/each}
      {#each sites as site (site.id)}
        <div class="ph-row still"><SiteIcon domain={site.domain} size={32} /><span class="ph-row-label">{site.domain}</span>
          <button type="button" class="ph-icon-btn" aria-label="Remove {site.domain}" onclick={() => dropSite(site)}><Icon name="close" size={20} /></button></div>
      {/each}
      {#if total === 0}<p class="ph-empty">No apps yet. Add one from the bottom bar.</p>{/if}
    {:else if total === 0}
      <button type="button" class="btn-primary btn-compact" onclick={openAdd}><Icon name="plus" size={14} />Add app or website</button>
    {:else}
      <div class="chips">
        <span class="lead">Used in</span>
        {#each shownApps as target (target.id)}
          {@const name = appLabel(target.executable, target.app_name)}
          <TargetChip label={name} onremove={() => dropApp(target)}><AppIcon exe={target.executable} label={name} size={16} /></TargetChip>
        {/each}
        {#each shownSites as site (site.id)}
          <TargetChip label={site.domain} title={`${site.domain} only, not other addresses on the same site`} onremove={() => dropSite(site)}><SiteIcon domain={site.domain} size={16} /></TargetChip>
        {/each}
        {#each shownSubApps as subApp (subApp.id)}
          {@const app = appLabel(subApp.executable, subApp.app_name)}
          <TargetChip label={subApp.label} detail={`in ${app}`} title={`${app} windows whose title ${PHRASE[subApp.match_mode]} "${subApp.title_pattern}"`} onremove={() => dropSubApp(subApp)}><SubAppIcon {subApp} label={app} /></TargetChip>
        {/each}
        {#if cut < total}<button type="button" class="btn-quiet btn-compact chip-action" onclick={() => { showAll = true; }}>Show {total - cut} more</button>
        {:else if total > CHIP_LIMIT + 2}<button type="button" class="btn-quiet btn-compact chip-action" onclick={() => { showAll = false; }}>Show fewer</button>{/if}
        <button type="button" class="btn-ghost btn-compact chip-action" aria-label="Add app or website" onclick={openAdd}><Icon name="plus" size={14} />Add</button>
      </div>
    {/if}
    {#if notice && !adding}
      <!-- Over the page, so removing one app never moves the next one from under the pointer. -->
      <div class="notice" use:portal={document.querySelector<HTMLElement>('.notices')} transition:fly={{ y: motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
        <span role="status">{notice.text}</span><button type="button" class="btn-quiet btn-compact" onclick={undo}><Icon name="undo" size={14} />Undo</button>
      </div>
    {/if}
  {#each notes.slice(0, 3) as text (text)}<p class="note"><Icon name="info" size={14} />{text}</p>{/each}
</section>

{#if adding}
  <AddTargetsDialog name={context.name} {picked} message={notice?.text ?? ''} onpick={(pick) => { haptic('light'); add(pick); }} onunpick={unpick} count={total} onclose={() => { adding = false; }} />
{/if}

<style>
  .where { margin-bottom: var(--s-6); }
  .chips { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2); }
  .lead { margin-right: var(--s-1); color: var(--ink-mute); font-size: var(--fs-body); }
  .chip-action { min-height: 30px; }
  .notice { display: flex; align-items: center; gap: var(--s-2); width: fit-content; max-width: 100%; min-height: 40px; padding: 4px 6px 4px 14px; border: 1px solid var(--line-strong); border-radius: var(--r-md); background: var(--bg-elev); box-shadow: var(--shadow-popover); color: var(--ink); font-size: var(--fs-small); font-weight: 500; overflow-wrap: anywhere; pointer-events: auto; }
  .notice .btn-quiet { flex: 0 0 auto; }
  .note { display: flex; align-items: flex-start; gap: 7px; margin: var(--s-2) 2px 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; overflow-wrap: anywhere; }
  .note :global(svg) { flex: 0 0 auto; margin-top: 2px; }
</style>
