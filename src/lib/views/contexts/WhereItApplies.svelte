<script lang="ts">
  import { fade } from 'svelte/transition';
  import type { Context, ContextSubApp, ContextTarget, ContextWebsiteTarget } from '../../stores';
  import { appLabel, assignApp, assignSubApp, assignWebsite, contextsStore, removeApp, removeWebsite } from '../../contextsStore.svelte';
  import { overlapNotes } from '../../contextTargets';
  import { classifyIpcError } from '../../errors';
  import { MOTION_MS, motionMs } from '../../motion';
  import { isAndroid } from '../../platform';
  import AppIcon from '../../components/AppIcon.svelte';
  import Icon from '../../components/Icon.svelte';
  import InfoTip from '../../components/InfoTip.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import SubAppIcon from '../../components/SubAppIcon.svelte';
  import AddTargetsDialog from './AddTargetsDialog.svelte';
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

  const removed = (label: string, undo: () => Promise<unknown>) => { notice = { text: `Removed ${label}.`, undo }; };
  function dropApp(target: ContextTarget) {
    const name = appLabel(target.executable, target.app_name);
    void attempt(async () => { await removeApp(target); removed(name, () => assignApp(context.id, { name, exe: target.executable, developer: target.developer })); });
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

<section class="ui-group" aria-labelledby="context-where-title">
  <div class="ui-group-head">
    <h3 id="context-where-title" class="ui-group-title title-tip">Where it applies <InfoTip label="Which group wins" text="Every app and website belongs to one group at most. If more than one still fits, the most specific wins. A sub-app comes before a website, and a website before its browser." /></h3>
  </div>
  <div class="ui-card target-strip">
    {#if total === 0}
      <div class="empty">
        <p>Add an app or website, and Verenu switches to this group whenever you dictate there.</p>
        <button type="button" class="btn-primary btn-compact" onclick={() => { adding = true; }}><Icon name="plus" size={14} />Add app or website</button>
      </div>
    {:else}
      <div class="chips">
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
        <button type="button" class="btn-ghost btn-compact chip-action" aria-label="Add app or website" onclick={() => { adding = true; }}><Icon name="plus" size={14} />Add</button>
      </div>
    {/if}
    {#if notice && !adding}
      <div class="notice" role="status" in:fade={{ duration: motionMs(MOTION_MS.fast) }}>
        <span>{notice.text}</span><button type="button" class="ui-link" onclick={undo}>Undo</button>
      </div>
    {/if}
  </div>
  {#each notes.slice(0, 3) as text (text)}<p class="note"><Icon name="info" size={14} />{text}</p>{/each}
</section>

{#if adding}
  <AddTargetsDialog name={context.name} {picked} message={notice?.text ?? ''} onpick={add} onclose={() => { adding = false; }} />
{/if}

<style>
  .title-tip { display: inline-flex; align-items: center; gap: 6px; }
  .chips { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2); padding: var(--s-3) var(--s-4); }
  .chip-action { min-height: 30px; }
  .empty { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--s-3) var(--s-6); padding: var(--s-4); }
  .empty p { flex: 1 1 280px; max-width: 58ch; margin: 0; color: var(--ink-soft); font-size: var(--fs-body); line-height: 1.5; text-wrap: pretty; }
  .notice { display: flex; align-items: baseline; gap: var(--s-3); padding: 9px var(--s-4); border-top: 1px solid var(--line-soft); color: var(--ink-soft); font-size: var(--fs-small); overflow-wrap: anywhere; }
  .notice .ui-link { flex: 0 0 auto; color: var(--ink-strong); }
  .note { display: flex; align-items: flex-start; gap: 7px; margin: var(--s-2) 2px 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; overflow-wrap: anywhere; }
  .note :global(svg) { flex: 0 0 auto; margin-top: 2px; }
</style>
