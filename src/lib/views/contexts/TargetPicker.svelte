<script lang="ts" module>
  import type { InstalledApp } from '../../appMappings';
  import type { ContextSubApp } from '../../stores';

  export type TargetPick =
    | { kind: 'app'; key: string; label: string; app: InstalledApp }
    | { kind: 'website'; key: string; label: string; domain: string }
    | { kind: 'sub-app'; key: string; label: string; subApp: ContextSubApp };

  export const appKey = (exe: string) => `app:${exe.trim().toLowerCase()}`;
  export const siteKey = (domain: string) => `site:${domain}`;
  export const subAppKey = (subApp: Pick<ContextSubApp, 'uuid'>) => `sub-app:${subApp.uuid}`;
</script>

<script lang="ts">
  import { cubicOut } from 'svelte/easing';
  import { slide } from 'svelte/transition';
  import { appLabel, contextsStore } from '../../contextsStore.svelte';
  import { isLikelyValidDomain, normalizeDomainInput } from '../../contextTargets';
  import { matchesAppSearch, rankAppMatches } from '../../components/appMappings/helpers';
  import { normalizeExe } from '../../appMappings';
  import { MOTION_MS, motionMs } from '../../motion';
  import { phone } from '../../phone/phone.svelte';
  import { isAndroid } from '../../platform';
  import AppIcon from '../../components/AppIcon.svelte';
  import Icon from '../../components/Icon.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import SubAppIcon from '../../components/SubAppIcon.svelte';

  let { picked, onpick, onunpick, withSubApps = true, suggestedSites = [], suggestedLabel = '', folded = false, onenter, input = $bindable(null) }: {
    /** Keys already in this group. */
    picked: Set<string>;
    onpick: (pick: TargetPick) => void;
    /** Lets a second tap take something out again. Without it, what is picked stays picked. */
    onunpick?: (pick: TargetPick) => void;
    withSubApps?: boolean;
    suggestedSites?: string[];
    suggestedLabel?: string;
    /** Show only the search field until someone goes to it. */
    folded?: boolean;
    /** Enter with nothing highlighted, which finishes the form this sits in. */
    onenter?: () => void;
    input?: HTMLInputElement | null;
  } = $props();

  const LIMIT = 60;
  const id = $props.id();
  let query = $state('');
  /** Nothing is highlighted until someone types or uses the arrows, so Enter never adds an app by surprise. */
  let active = $state(-1);
  let list = $state<HTMLDivElement | null>(null);
  // It stays open after that, so leaving the field never moves what someone is about to click.
  let visited = $state(false);
  const open = $derived(!folded || visited || Boolean(query));

  type Option = { pick: TargetPick; detail: string; owner: string | null; picked: boolean };
  type Section = { title: string; options: Option[] };

  const groupName = (contextId: number | null | undefined) => contextsStore.contexts.find((context) => context.id === contextId && !context.is_everywhere)?.name ?? null;

  function option(pick: TargetPick, contextId: number | null | undefined, detail = ''): Option {
    const isPicked = picked.has(pick.key);
    return { pick, detail, owner: isPicked ? null : groupName(contextId), picked: isPicked };
  }

  const siteOption = (domain: string) => option({ kind: 'website', key: siteKey(domain), label: domain, domain }, contextsStore.websites.find((site) => site.domain === domain)?.context_id);

  const typedDomain = $derived.by(() => {
    const domain = normalizeDomainInput(query);
    return isLikelyValidDomain(domain) ? domain : null;
  });

  const sections = $derived.by<Section[]>(() => {
    const q = query.trim().toLowerCase();
    const out: Section[] = [];
    if (typedDomain) out.push({ title: 'Website', options: [siteOption(typedDomain)] });
    else if (!q && suggestedSites.length) out.push({ title: suggestedLabel, options: suggestedSites.map(siteOption) });
    else if (q) {
      const known = contextsStore.websites.filter((site) => site.domain.includes(q)).slice(0, 5);
      if (known.length) out.push({ title: 'Websites', options: known.map((site) => siteOption(site.domain)) });
    }

    if (withSubApps && !isAndroid) {
      // Before a search, only the ones still waiting for a group, so the apps stay in view.
      const subApps = contextsStore.subApps.filter((subApp) => !q ? !subApp.context_id && !picked.has(subAppKey(subApp)) : subApp.label.toLowerCase().includes(q) || appLabel(subApp.executable, subApp.app_name).toLowerCase().includes(q));
      if (subApps.length) out.push({ title: 'Sub-apps', options: subApps.map((subApp) => option({ kind: 'sub-app', key: subAppKey(subApp), label: subApp.label, subApp }, subApp.context_id, `in ${appLabel(subApp.executable, subApp.app_name)}`)) });
    }

    const owners = new Map(contextsStore.targets.map((target) => [normalizeExe(target.executable), target.context_id]));
    const apps = rankAppMatches(contextsStore.installedApps, query)
      .map((app) => option({ kind: 'app', key: appKey(app.exe), label: app.name, app }, owners.get(normalizeExe(app.exe))));
    // Before a search, lead with the apps nothing else uses yet. On a phone the list keeps its order, so a row never moves away under a finger.
    if (!q && !phone.on) apps.sort((a, b) => Number(Boolean(a.owner)) - Number(Boolean(b.owner)));
    if (apps.length) out.push({ title: out.length ? 'Apps' : '', options: apps.slice(0, LIMIT) });
    return out;
  });
  const options = $derived(sections.flatMap((section) => section.options));
  const hiddenApps = $derived(Math.max(0, contextsStore.installedApps.filter((app) => matchesAppSearch(app, query)).length - LIMIT));

  $effect(() => { active = query.trim() ? 0 : -1; if (list) list.scrollTop = 0; });

  function choose(item: Option | undefined) {
    if (!item) return;
    if (item.picked) {
      if (phone.on) onunpick?.(item.pick);
      return;
    }
    onpick(item.pick);
    if (query) query = '';
    // Tapping a row on a phone must not bring up the keyboard and hide half the list.
    if (!phone.on || document.activeElement === input) input?.focus({ preventScroll: true });
  }

  function onkeydown(event: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && options.length) {
      event.preventDefault();
      active = active < 0 ? (step > 0 ? 0 : options.length - 1) : (active + step + options.length) % options.length;
      document.getElementById(`${id}-${active}`)?.scrollIntoView({ block: 'nearest' });
    } else if (event.key === 'Enter') {
      event.preventDefault();
      if (active < 0 && !query.trim()) onenter?.();
      else choose(options[active]);
    } else if (event.key === 'Escape' && query) {
      event.preventDefault();
      event.stopPropagation();
      query = '';
    }
  }
</script>

<div class="picker">
  <div class="picker-search">
    <Icon name="search" size={15} />
    <input
      bind:this={input}
      bind:value={query}
      class="ui-input"
      type="text"
      role="combobox"
      aria-label="Search apps or type a website"
      aria-expanded={open}
      aria-controls={open ? `${id}-list` : undefined}
      aria-activedescendant={open && active >= 0 && options.length ? `${id}-${active}` : undefined}
      placeholder={phone.on ? 'App or website' : 'Search apps, or type a website like mail.google.com'}
      enterkeyhint={phone.on ? 'done' : undefined}
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      onfocus={() => { visited = true; }}
      {onkeydown}
    />
  </div>
  {#if open}<div bind:this={list} id="{id}-list" transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }} class="picker-list scrollbar-standard" role="listbox" aria-label="Apps and websites" tabindex="-1">
    {#each sections as section, s (section.title)}
      {@const start = sections.slice(0, s).reduce((sum, item) => sum + item.options.length, 0)}
      <div role="group" aria-label={section.title || 'Apps'}>
        {#if section.title}<div class="picker-title" aria-hidden="true">{section.title}</div>{/if}
        {#each section.options as item, i (item.pick.key)}
          {@const index = start + i}
          <!-- The search field keeps focus and handles the keyboard for the whole list. -->
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div id="{id}-{index}" class="picker-option" class:is-active={index === active} class:is-picked={item.picked} role="option" tabindex="-1" aria-selected={item.picked} aria-disabled={item.picked && !(phone.on && onunpick)}
            onpointerdown={(event) => event.preventDefault()} onclick={() => choose(item)}>
            {#if item.pick.kind === 'app'}<AppIcon exe={item.pick.app.exe} label={item.pick.label} size={phone.on ? 32 : 18} />
            {:else if item.pick.kind === 'website'}<SiteIcon domain={item.pick.domain} size={phone.on ? 32 : 18} />
            {:else}<SubAppIcon subApp={item.pick.subApp} label={item.pick.label} size={18} />{/if}
            <span class="picker-name" title={item.pick.label}>{item.pick.label}{#if phone.on && item.owner}<small>In {item.owner}</small>{/if}</span>
            {#if item.detail}<span class="picker-detail">{item.detail}</span>{/if}
            {#if phone.on}
              <span class="picker-check" class:on={item.picked} aria-hidden="true"><Icon name={item.picked ? 'check' : 'plus'} size={18} stroke={2.2} /></span>
            {:else if item.picked}<span class="picker-state"><Icon name="check" size={13} />Added</span>
            {:else if item.owner}<span class="picker-state" title={`Moves here from ${item.owner}`}>Moves from <span class="picker-owner">{item.owner}</span></span>{/if}
          </div>
        {/each}
      </div>
    {/each}
    {#if options.length === 0}
      <p class="picker-empty">
        {#if !contextsStore.installedAppsLoaded && !query.trim()}Looking for your apps…
        {:else if query.trim()}Nothing found for "{query.trim()}". For a website, type its whole address, like mail.google.com.
        {:else}No apps found. You can still type a website address above.{/if}
      </p>
    {:else if hiddenApps > 0}
      <p class="picker-more">Search to find {hiddenApps} more {hiddenApps === 1 ? 'app' : 'apps'}.</p>
    {/if}
  </div>{/if}
</div>

<style>
  .picker { display: flex; flex-direction: column; overflow: hidden; border: 1px solid var(--line-strong); border-radius: var(--r-sm); background: var(--card); }
  .picker:focus-within { border-color: color-mix(in srgb, var(--accent) 60%, var(--line-strong)); box-shadow: var(--ui-focus-ring); }
  .picker-search { position: relative; display: flex; align-items: center; color: var(--ink-faint); }
  .picker-search :global(svg) { position: absolute; left: 12px; pointer-events: none; }
  .picker-search input { width: 100%; min-width: 0; height: 40px; padding-left: 35px; border: 0; border-radius: 0; background: transparent; text-overflow: ellipsis; }
  .picker-search input:focus-visible { box-shadow: none; }
  .picker-list { height: 178px; padding: 4px; border-top: 1px solid var(--line); overflow-y: auto; overscroll-behavior: contain; }
  @media (max-height: 640px) { .picker-list { height: 88px; } }
  .picker-title { padding: 8px 8px 4px; color: var(--ink-mute); font-size: var(--fs-caption); font-weight: 500; }
  .picker-option { display: flex; align-items: center; gap: 10px; min-height: 34px; padding: 4px 8px; border-radius: var(--r-xs); color: var(--ink-strong); font-size: var(--fs-body); cursor: pointer; }
  .picker-option.is-active, .picker-option:not(.is-picked):hover { background: var(--control-hover); }
  .picker-option.is-picked { color: var(--ink-mute); cursor: default; }
  .picker-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .picker-detail { flex: 0 1 auto; overflow: hidden; color: var(--ink-mute); font-size: var(--fs-small); text-overflow: ellipsis; white-space: nowrap; }
  .picker-state { display: inline-flex; flex: 0 0 auto; align-items: center; gap: 4px; max-width: 45%; margin-left: auto; color: var(--ink-mute); font-size: var(--fs-small); white-space: nowrap; }
  .picker-owner { overflow: hidden; color: var(--ink-soft); font-weight: 500; text-overflow: ellipsis; }
  .picker-empty, .picker-more { margin: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; text-wrap: balance; }
  .picker-empty { padding: 28px 24px; text-align: center; overflow-wrap: anywhere; }
  .picker-more { padding: 8px; }
  :global(:root[data-android='true']) .picker-option { min-height: 48px; font-size: 15px; }
  :global(:root[data-phone='true']) .picker { flex: 1; min-height: 0; border: 0; border-radius: 0; background: none; box-shadow: none; }
  :global(:root[data-phone='true']) .picker-search { order: 2; flex: none; margin: 10px 0 0; border-radius: 14px; background: var(--s2); color: var(--ink-mute); }
  :global(:root[data-phone='true']) .picker-search input { height: 52px; padding: 0 16px 0 46px; border-radius: 14px; background: none; }
  :global(:root[data-phone='true']) .picker-search :global(svg) { left: 16px; width: 20px; height: 20px; }
  :global(:root[data-phone='true']) .picker-list { flex: 0 1 auto; height: auto; max-height: 232px; padding: 0; border: 0; scrollbar-width: none; }
  :global(:root[data-phone='true']) .picker-list::-webkit-scrollbar { display: none; }
  :global(:root[data-phone='true']) .picker-title { padding: 12px 0 4px; font-size: 14px; }
  :global(:root[data-phone='true']) .picker-option { gap: 14px; min-height: 58px; padding: 0; border-radius: 0; background: none; color: var(--ink); font-size: 17px; font-weight: 500; transition: opacity 140ms; }
  :global(:root[data-phone='true']) .picker-option:active { opacity: 0.55; }
  :global(:root[data-phone='true']) .picker-name { flex: 1; }
  .picker-name small { display: block; color: var(--ink-mute); font-size: 14px; font-weight: 400; line-height: 1.3; }
  .picker-check { display: grid; flex: none; place-items: center; width: 36px; height: 36px; border-radius: 50%; background: var(--s2); color: var(--ink); transition: background-color 160ms, color 160ms; }
  .picker-check.on { background: var(--ink); color: var(--paper); }
  :global(:root[data-phone='true']) :is(.picker-empty, .picker-more) { padding: 16px 0; font-size: 16px; text-align: left; }
  /* In the add sheet the list fills the space and the field stays under a thumb, right above the keyboard. */
  :global(:root[data-phone='true'] .add-targets-dialog) .picker-list { flex: 1 1 0; max-height: none; }
</style>
