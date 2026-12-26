<script lang="ts">
  import type { Snippet } from '../../stores';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx, pageSwap } from '../../motion';
  import EmptyState from '../../components/EmptyState.svelte';
  import { fmtDate } from './helpers';

  let { selected, inspectorDir, deleteTarget, onEdit, onDelete }: {
    selected: Snippet | null;
    inspectorDir: 1 | -1;
    deleteTarget: number | null;
    onEdit: (s: Snippet) => void;
    onDelete: (id: number) => void;
  } = $props();
</script>

<div class="inspector-col">
  {#if selected}
    {#key selected.id}
      <div class="ui-card inspector" in:pageSwap={{ axis: 'x', distance: inspectorDir * motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base) }}>
        <h2 class="insp-title" dir="auto">{selected.trigger}</h2>
        <p class="insp-text insp-expansion scrollbar-standard" dir="auto">{selected.expansion}</p>
        {#if selected.instructions}
          <div class="insp-instructions">
            <div class="insp-label">Instructions for cleanup</div>
            <p class="insp-text" dir="auto">{selected.instructions}</p>
          </div>
        {/if}
        <dl class="insp-facts">
          <dt>Used</dt><dd>{selected.use_count === 0 ? 'Not yet' : selected.use_count === 1 ? 'Once' : `${selected.use_count.toLocaleString()} times`}</dd>
          <dt>Added</dt><dd>{fmtDate(selected.created_at)}</dd>
        </dl>
        <div class="insp-actions">
          <button type="button" class={deleteTarget === selected.id ? 'btn-danger btn-compact' : 'btn-quiet btn-compact'} onclick={() => onDelete(selected!.id)}>{deleteTarget === selected.id ? 'Confirm delete' : 'Delete'}</button>
          <button type="button" class="btn-ghost btn-compact" onclick={() => onEdit(selected!)}>Edit</button>
        </div>
      </div>
    {/key}
  {:else}
    <div class="ui-card"><EmptyState icon="scissors" title="Select a snippet" description="Its details show up here." /></div>
  {/if}
</div>

<style>
  .insp-expansion { max-height: 180px; overflow-y: auto; white-space: pre-wrap; }
  .insp-instructions { margin-top: var(--s-4); }
  .insp-label { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; }
  .insp-instructions .insp-text { margin-top: 2px; white-space: pre-wrap; }
</style>
