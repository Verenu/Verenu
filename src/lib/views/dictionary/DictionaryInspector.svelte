<script lang="ts">
  import type { DictionaryEntry } from '../../stores';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx, pageSwap } from '../../motion';
  import EmptyState from '../../components/EmptyState.svelte';
  import { confidenceLabel, fmtDate } from './helpers';

  let { selected, inspectorDir, deleteTarget, onEdit, onDelete }: {
    selected: DictionaryEntry | null;
    inspectorDir: 1 | -1;
    deleteTarget: number | null;
    onEdit: (e: DictionaryEntry) => void;
    onDelete: (id: number) => void;
  } = $props();
</script>

<div class="inspector-col">
  {#if selected}
    {#key selected.id}
      <div class="ui-card inspector" in:pageSwap={{ axis: 'x', distance: inspectorDir * motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base) }}>
        <h2 class="insp-title" dir="auto">{selected.term}</h2>
        {#if selected.mistake}<p class="insp-text insp-often">Often heard as "{selected.mistake}"</p>{/if}
        {#if selected.auto_learned}<p class="insp-text"><span class="ui-badge insp-auto-badge">Learned from your corrections</span></p>{/if}
        <dl class="insp-facts">
          {#if selected.auto_learned}<dt>Confidence</dt><dd>{confidenceLabel(selected.confidence_tier)}</dd>{/if}
          {#if selected.correction_count > 0}<dt>Corrections</dt><dd>{selected.correction_count.toLocaleString()}</dd>{/if}
          <dt>Added</dt><dd>{fmtDate(selected.created_at)}</dd>
          {#if selected.last_seen_at}<dt>Last seen</dt><dd>{fmtDate(selected.last_seen_at)}</dd>{/if}
        </dl>
        <div class="insp-actions">
          <button type="button" class={deleteTarget === selected.id ? 'btn-danger btn-compact' : 'btn-quiet btn-compact'} onclick={() => onDelete(selected!.id)}>{deleteTarget === selected.id ? 'Confirm delete' : 'Delete'}</button>
          <button type="button" class="btn-ghost btn-compact" onclick={() => onEdit(selected!)}>Edit</button>
        </div>
      </div>
    {/key}
  {:else}
    <div class="ui-card"><EmptyState icon="book" title="Select a term" description="Its details show up here." /></div>
  {/if}
</div>
