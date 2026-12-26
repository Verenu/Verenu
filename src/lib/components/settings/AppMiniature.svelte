<script module lang="ts">
  export type MiniatureScreen = 'home' | 'insights' | 'settings';
</script>

<script lang="ts">
  import type { icons } from '../../icons';
  import { contextsStore, orderedContexts } from '../../contextsStore.svelte';
  import { hotkeyLabels } from '../../hotkey.svelte';
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import { isAndroid, isMac, defaultHotkey, formatKeyLabel } from '../../platform';
  import { visibleSettingsSections } from '../../settingsSections';
  import DictateHint from '../../views/home/DictateHint.svelte';
  import StatsCard from '../../views/home/StatsCard.svelte';
  import Brand from '../layout/Brand.svelte';
  import ContextIcon from '../ContextIcon.svelte';
  import Group from '../Group.svelte';
  import Icon from '../Icon.svelte';
  import PageHeader from '../PageHeader.svelte';
  import Row from '../Row.svelte';
  import Segmented from '../Segmented.svelte';
  import Toggle from '../Toggle.svelte';

  /**
   * The app drawn small, from the app's own components and theme tokens. It is a picture: inert, hidden from
   * assistive technology, and still. `cut` shows a corner of one page, for a card: small, but with every kind of
   * color a theme sets. `blank` keeps the space without drawing anything in it.
   */
  let { screen = 'home', cut = false, blank = false }: { screen?: MiniatureScreen; cut?: boolean; blank?: boolean } = $props();
  const page = $derived(cut ? 'insights' : screen);

  const nav: { id: MiniatureScreen | 'contexts' | 'style'; label: string; icon: keyof typeof icons }[] = [
    { id: 'home', label: 'Home', icon: 'home' },
    { id: 'insights', label: 'Insights', icon: 'chart' },
    ...(isAndroid ? [{ id: 'contexts' as const, label: 'Contexts', icon: 'layers' as const }] : []),
    { id: 'style', label: 'Style', icon: 'pencil' },
  ];
  const groups = $derived(orderedContexts(contextsStore.contexts).slice(0, 4));
  const sections = visibleSettingsSections({ isMac, devMode: false }).slice(0, 2);
  // A picture of the app, so it shows the usual keys even while the shortcut is not working.
  const keys = $derived(desktopShortcut('dictation')?.active === null ? defaultHotkey.map(formatKeyLabel) : hotkeyLabels());

  // Sample text on purpose: a picture of the app must not show what someone dictated.
  const history: { app: string; time: string; text: string }[] = [
    { app: 'Mail', time: '9:41', text: 'Can we move the review to Thursday? I need one more day for the notes.' },
    { app: 'Notes', time: '9:26', text: 'Three things to check: the build number, the installer, and the changelog.' },
    { app: 'Chat', time: '8:58', text: 'Sounds good, see you at three.' },
    { app: 'Notes', time: '8:40', text: 'Please add oat milk, coffee filters, and dish soap to the list.' },
    { app: 'Editor', time: '8:12', text: 'Read the settings in one call, so the page never shows half of them.' },
    { app: 'Mail', time: '7:55', text: 'I cut the introduction in half and moved the example to the first page.' },
  ];
  const stats = { total_words: 12400, avg_wpm: 142, day_streak: 12 };
  const days = [38, 52, 44, 61, 58, 24, 18, 49, 66, 71, 57, 63, 32, 26, 54, 69, 78, 72, 81, 40, 35, 68, 84, 92];
  const nothing = () => {};

  /** All bars as one shape, so a chart is one element. */
  function barShape(values: number[]): string {
    const step = 100 / values.length;
    const points = values.flatMap((value, index) => {
      const [left, right, top] = [index * step + step * 0.12, (index + 1) * step - step * 0.12, 100 - value];
      return [`${left}% 100%`, `${left}% ${top}%`, `${right}% ${top}%`, `${right}% 100%`];
    });
    return `polygon(${points.join(',')})`;
  }
</script>

<div class="mini" class:cut class:phone={isAndroid} inert aria-hidden="true">
  {#if !blank}
    <div class="scene">
      {#if !isAndroid}
        <div class="side">
          <Brand />
          {#if page === 'settings'}
            {#each sections as section (section.group)}
              <span class="side-label">{section.group}</span>
              <div class="list tight">
                {#each section.items as item (item.id)}
                  <span class="item" class:active={item.id === 'text'}><Icon name={item.icon} /><span>{item.label}</span></span>
                {/each}
              </div>
            {/each}
          {:else}
            <div class="list">
              {#each nav as item (item.id)}
                <span class="item" class:active={item.id === page}><Icon name={item.icon} /><span>{item.label}</span></span>
              {/each}
            </div>
            {#if !cut && groups.length}
              <span class="side-label">Contexts</span>
              <div class="list tight">
                {#each groups as group (group.id)}
                  <span class="item">
                    <span class="group-icon" style:color={group.color || null}>{#if group.is_everywhere}<Icon name="globe" />{:else}<ContextIcon icon={group.icon} size={16} />{/if}</span>
                    <span>{group.name}</span>
                  </span>
                {/each}
              </div>
            {/if}
          {/if}
          {#if !cut}
            <div class="side-foot"><span class="item">{#if page === 'settings'}<Icon name="chevronLeft" /><span>Back to app</span>{:else}<Icon name="settings" /><span>Settings</span>{/if}</span></div>
          {/if}
        </div>
      {/if}

      <div class="page" class:narrow={page === 'settings'}>
        {#if page === 'home'}
          <PageHeader title="Welcome back">
            <DictateHint keyLabels={keys} android={isAndroid} />
            {#snippet actions()}{#if !isAndroid}<StatsCard {stats} today={{ words: 1284, partial: false }} />{/if}{/snippet}
          </PageHeader>
          <div class="day">Today</div>
          {#each isAndroid ? history.slice(0, 4) : history as entry (entry.time)}
            <div class="history-row">
              <span class="app"><i>{entry.app[0]}</i>{entry.app}</span>
              <span class="text">{entry.text}</span>
              <span class="time ui-num">{entry.time}</span>
            </div>
          {/each}
        {:else if page === 'insights'}
          <PageHeader title="Insights" />
          {#if !cut}
            <p class="recap">You spoke <b>59,570 words</b> in the last 30 days, and saved about <b>18 hours</b> of typing.</p>
          {/if}
          <div class="ui-card chart">
            <span class="chart-title">Words per day</span>
            {#if cut}<strong class="ui-num">59,570</strong>{/if}
            <div class="bars" style:clip-path={barShape(cut ? days.slice(-12) : days)}></div>
            {#if !cut}
              <div class="figures">
                <span>Dictations<b>708</b></span><span>Speaking pace<b>144</b></span><span>Days you dictated<b>26</b></span><span>Streak<b>12 days</b></span>
              </div>
            {/if}
          </div>
        {:else}
          <PageHeader title="Text" />
          <Group>
            <Row label="Clean up my text" description="Fix filler words, punctuation, and false starts."><Toggle checked onchange={nothing} /></Row>
            <Row label="Tone">
              <Segmented value="casual" label="Tone" options={[{ value: 'formal', label: 'Formal' }, { value: 'casual', label: 'Casual' }]} onchange={nothing} />
            </Row>
            <Row label="Read the text around the cursor"><Toggle checked={false} onchange={nothing} /></Row>
          </Group>
          <div class="buttons">
            <button type="button" class="btn-primary" tabindex="-1">Save changes</button>
            <button type="button" class="btn-ghost" tabindex="-1">Cancel</button>
            <span class="ui-badge ui-badge--ok">Ready</span><span class="ui-badge ui-badge--warn">Slow</span><span class="ui-badge ui-badge--bad">Failed</span>
          </div>
        {/if}
      </div>

      {#if isAndroid && !cut}
        <div class="tabs">
          {#each nav as item (item.id)}<span class:active={item.id === page}><Icon name={item.icon} size={20} /></span>{/each}
          <span class:active={page === 'settings'}><Icon name="settings" size={20} /></span>
        </div>
      {/if}
      {#if !cut && !isAndroid}
        <div class="pill">{#each [7, 13, 18, 11, 15, 8, 5] as height, index (index)}<i style:height="{height}px"></i>{/each}</div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .mini {
    background: var(--paper);
    --mini-w: 880;
    --mini-h: 432;
    --mini-side: 200px;
    --native-titlebar-height: 32px;
    --native-chrome-below-clearance: 0px;
    aspect-ratio: var(--mini-w) / var(--mini-h);
    contain: strict;
    container-type: inline-size;
    overflow: hidden;
    pointer-events: none;
    user-select: none;
    width: 100%;
  }
  .mini.cut { --mini-w: 400; --mini-h: 236; --mini-side: 124px; }
  .mini.phone { --mini-w: 400; --mini-h: 356; }
  .mini.phone.cut { --mini-w: 300; --mini-h: 210; }

  /* Laid out at full size and scaled as one still picture. tan(atan2()) turns two lengths into a plain number. */
  .scene {
    background: var(--paper);
    color: var(--ink);
    display: flex;
    font-family: var(--sans);
    height: calc(var(--mini-h) * 1px);
    overflow: hidden;
    position: relative;
    transform: scale(tan(atan2(100cqw, calc(var(--mini-w) * 1px))));
    transform-origin: 0 0;
    width: calc(var(--mini-w) * 1px);
  }
  .phone .scene { flex-direction: column; }

  .side { background: var(--sidebar-bg); border-right: 1px solid var(--line); display: flex; flex: 0 0 var(--mini-side); flex-direction: column; min-width: 0; }
  .list { display: flex; flex-direction: column; gap: 2px; padding: 14px 8px 0; }
  .list.tight { gap: 1px; padding-top: 0; }
  .item { align-items: center; border-radius: var(--r-sm); color: var(--ink-soft); display: flex; font-size: 13px; font-weight: 450; gap: 10px; height: 32px; line-height: 20px; padding: 0 10px; }
  .item > span:last-child { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .item > :global(svg), .group-icon { color: var(--ink-mute); flex: none; }
  .item.active { background: var(--control-active); color: var(--ink); font-weight: 550; }
  .item.active > :global(svg) { color: var(--ink); }
  .side-label { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; padding: 16px 18px 6px; }
  .side-foot { border-top: 1px solid var(--line); margin-top: auto; padding: 8px; }

  .page { flex: 1; min-width: 0; padding: 26px 32px 0; }
  .page.narrow { padding-inline: 56px; }
  .page :global(.ui-page-head) { flex-wrap: nowrap; margin-bottom: 18px; }
  .day { border-bottom: 1px solid var(--line); color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 20px; padding-bottom: 8px; }
  .history-row { align-items: center; border-bottom: 1px solid var(--line-soft); display: flex; font-size: var(--fs-body); gap: 16px; line-height: 21px; padding: 11px 0; white-space: nowrap; }
  .app { align-items: center; color: var(--ink-mute); display: flex; flex: 0 0 72px; font-size: var(--fs-small); gap: 9px; }
  .app i { background: var(--accent-soft); border-radius: 4px; color: var(--accent-ink); display: grid; flex: none; font-size: 10px; font-style: normal; font-weight: 600; height: 18px; place-items: center; width: 18px; }
  .text { color: var(--ink-strong); flex: 1; overflow: hidden; text-overflow: ellipsis; }
  .time { color: var(--ink-mute); font-size: var(--fs-small); }

  .cut .page { padding: 18px 18px 0; }
  .cut .page :global(.ui-page-head) { margin-bottom: 12px; }
  .cut .page :global(.ui-page-title) { font-size: 20px; }
  .cut .list { padding-inline: 6px; }
  .cut .item { gap: 8px; padding-inline: 8px; }
  .cut .chart { margin-top: 0; padding: 12px 14px 0; }
  .cut .chart-title { color: var(--ink-mute); display: block; font-size: var(--fs-small); font-weight: 400; }
  .cut .chart strong { display: block; font-size: 22px; font-weight: 620; letter-spacing: -0.02em; line-height: 1.3; }
  .cut .bars { height: 92px; margin-top: 10px; }
  .phone .page { overflow: hidden; padding: 20px 18px 0; }

  .recap { color: var(--ink-mute); font-size: 22px; font-weight: 500; letter-spacing: -0.02em; line-height: 1.3; margin: 0; max-width: 520px; }
  .recap b { color: var(--ink); font-weight: 600; }
  .figures { border-top: 1px solid var(--line-soft); display: flex; justify-content: space-between; margin: 0 -16px; padding: 10px 16px 12px; }
  .figures span { color: var(--ink-mute); font-size: var(--fs-small); }
  .figures b { color: var(--ink-strong); display: block; font-size: var(--fs-heading); font-weight: 600; line-height: 1.4; }
  .phone .figures span:nth-child(n + 3) { display: none; }
  .chart { margin-top: 16px; padding: 14px 16px 0; }
  .chart-title { font-size: var(--fs-body); font-weight: 600; }
  .bars { background: var(--voice); height: 112px; margin-top: 12px; }

  .buttons { align-items: center; display: flex; gap: 8px; margin-top: 18px; }
  .buttons > .ui-badge:first-of-type { margin-left: auto; }
  .phone .buttons { flex-wrap: wrap; }

  .tabs { background: var(--sidebar-bg); border-top: 1px solid var(--line); display: flex; flex: none; justify-content: space-around; padding: 10px 8px; position: relative; }
  .tabs span { border-radius: var(--r-full); color: var(--ink-mute); padding: 5px 16px; }
  .tabs .active { background: var(--control-active); color: var(--ink); }

  .pill {
    align-items: center;
    background: var(--pill-bg);
    border: 1px solid var(--pill-line);
    border-radius: var(--r-full);
    bottom: 18px;
    box-shadow: 0 2px 8px rgb(0 0 0 / 18%);
    display: flex;
    gap: 3px;
    height: 34px;
    left: calc(50% + var(--mini-side) / 2);
    padding: 0 16px;
    position: absolute;
    transform: translateX(-50%);
  }
  .pill i { background: var(--pill-bar); border-radius: 2px; width: 3px; }
</style>
