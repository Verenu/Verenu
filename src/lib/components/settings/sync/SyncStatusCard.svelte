<script lang="ts">
  import Icon from '../../Icon.svelte';
  import type { icons } from '../../../icons';
  import type { SyncSummary } from './deviceState';

  let { summary, thisIcon, otherIcon, count, syncing = false, onsync, restarting = false, onrestart }: {
    summary: SyncSummary | null;
    thisIcon: keyof typeof icons;
    /** Icon of the only other device. Several devices show their number instead. */
    otherIcon: keyof typeof icons;
    count: number;
    syncing?: boolean;
    /** Syncs every device that can be reached. Left out when there is none. */
    onsync?: () => void;
    restarting?: boolean;
    /** Starts sync on this device again. Left out while it runs. */
    onrestart?: () => void;
  } = $props();

  const tone = $derived(summary?.tone ?? 'quiet');
</script>

<div class="ui-card status" data-tone={tone} aria-busy={!summary}>
  <div class="link" aria-hidden="true">
    <span class="end"><Icon name={thisIcon} size={20} /></span>
    <span class="wire">{#if tone === 'busy'}<i></i>{/if}</span>
    <span class="end" class:empty={count === 0}>
      {#if count > 1}<b class="ui-num">{count}</b>{:else}<Icon name={count ? otherIcon : 'plus'} size={count ? 20 : 16} />{/if}
    </span>
  </div>
  <div class="words" role="status">
    <strong>{summary?.title ?? 'Checking sync…'}</strong>
    {#if summary?.detail}<span>{summary.detail}</span>{/if}
  </div>
  {#if onsync}<button type="button" class="btn-ghost btn-compact all" disabled={syncing} onclick={onsync}><span class="glyph" class:spin={syncing}><Icon name="refresh" size={14} /></span>{syncing ? 'Syncing…' : 'Sync now'}</button>{/if}
  {#if onrestart}<button type="button" class="btn-ghost btn-compact all" disabled={restarting} onclick={onrestart}>{restarting ? 'Trying…' : summary?.retry}</button>{/if}
</div>

<style>
  .status { align-items: center; display: flex; gap: var(--s-5); padding: var(--s-5); }
  .link { align-items: center; display: flex; flex: 0 0 auto; }
  .end { align-items: center; background: var(--paper-2); border: 1px solid var(--line); border-radius: var(--r-md); color: var(--ink-soft); display: flex; height: 44px; justify-content: center; width: 44px; }
  .end.empty { background: transparent; border-color: var(--line-strong); border-style: dashed; color: var(--ink-faint); }
  .end b { color: var(--ink-strong); font-size: var(--fs-heading); font-weight: 600; }
  .wire { border-top: 2px dashed var(--line-strong); height: 0; overflow: visible; position: relative; width: 28px; }
  [data-tone='ok'] .wire { border-top-color: var(--success); border-top-style: solid; }
  [data-tone='busy'] .wire { border-top-color: color-mix(in srgb, var(--voice) 35%, transparent); border-top-style: solid; }
  [data-tone='warn'] .wire { border-top-color: var(--warning); }
  [data-tone='bad'] .wire { border-top-color: var(--danger); }
  .wire i { animation: wire-travel 1.2s var(--ui-ease-in-out) infinite alternate; background: var(--voice); border-radius: 50%; height: 8px; left: 0; position: absolute; top: -5px; width: 8px; }
  .words { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
  .words strong { color: var(--ink); font-size: var(--fs-heading); font-weight: 600; letter-spacing: -0.01em; line-height: 1.3; overflow-wrap: anywhere; }
  .words span { color: var(--ink-mute); font-size: var(--fs-body); line-height: 1.45; overflow-wrap: anywhere; text-wrap: pretty; }

  .words { flex: 1 1 auto; min-width: 0; }
  .all { flex: 0 0 auto; }
  .glyph { display: grid; }
  .glyph.spin { animation: turn 1s linear infinite; }
  /* The line is drawn from this device to the others when a sync lands. */
  [data-tone='ok'] .wire { transform-origin: 0 50%; animation: join 420ms var(--ui-ease-out); }
  @keyframes join { from { transform: scaleX(0); } }
  @keyframes turn { to { transform: rotate(360deg); } }

  @keyframes wire-travel { from { transform: translateX(0); } to { transform: translateX(20px); } }
  @media (prefers-reduced-motion: reduce) { .glyph.spin, [data-tone='ok'] .wire { animation: none; } .wire i { animation: none; transform: translateX(10px); } }
  @container settings-panel (max-width: 540px) { .status { align-items: flex-start; flex-direction: column; gap: var(--s-4); } }
</style>
