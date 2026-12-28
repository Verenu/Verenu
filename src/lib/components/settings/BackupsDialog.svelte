<script lang="ts">
  import { tick, untrack, type Snippet } from 'svelte';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { fade } from 'svelte/transition';
  import { MOTION_MS, motionMs, menuPop } from '../../motion';
  import type { ProviderId } from '../../settings';
  import Dialog from '../Dialog.svelte';
  import Icon from '../Icon.svelte';
  import { doerName, THIS_DEVICE } from './dictationRoute';
  import type { LocalControls } from './modelStates';
  import { modelDisplayLabel, qualifiedModelLabel, splitModelId, type TaskType } from './models';

  /** What takes over one step, in order. Every change is saved at once, like everything else in Settings. */
  let { type, main, automatic, ids, partner, ready, turnedDown = [], local, mark, onadd, onremove, onmove, restoreFocus, onclose }: {
    type: TaskType;
    /** What does the step now, or is one of those that may start it when `automatic`. */
    main: string;
    automatic: boolean;
    ids: string[];
    /** The one that is compared with the chosen model each time, so it is more than a backup. */
    partner: string | null;
    /** The models that can really run. A backup that is not here needs a key or a download first. */
    ready: string[];
    /** Services that did not accept their key. */
    turnedDown?: (string | null)[];
    local: LocalControls;
    mark: Snippet<[ProviderId]>;
    onadd: (event: MouseEvent) => void;
    onremove: (id: string) => void;
    onmove: (id: string, delta: -1 | 1) => void;
    /** The button that opened this can be gone by the time it closes. */
    restoreFocus?: () => HTMLElement | null;
    onclose: () => void;
  } = $props();

  const task = $derived(type === 'transcription' ? 'speech' : 'cleanup');
  const doer = $derived(main === doerName('local') ? THIS_DEVICE : main);
  const description = $derived(automatic ? `${main} or one of these goes first, whichever is fastest. If it does not answer, the others are tried. Once you change this list, ${main} always goes first.`
    : !ids.length ? `Add one that takes over when ${doer} does not answer.`
    : partner ? `The first one hears every dictation too, to compare.${ids.length > 1 ? ' If both do not answer, the others are tried from top to bottom.' : ''}`
    : `If ${doer} does not answer, these are tried from top to bottom.`);
  /** The page counts the compared one with the chosen model, so here it is not called a backup either. */
  const title = $derived(automatic ? `Other services for ${task}` : partner ? `Second ${task} model${ids.length > 1 ? ' and backups' : ''}` : `Backups for ${task}`);
  const rows = $derived(ids.flatMap((id) => {
    const parsed = splitModelId(id);
    if (!parsed) return [];
    return [{
      id, provider: parsed.provider,
      service: doerName(parsed.provider),
      model: modelDisplayLabel(parsed.provider, parsed.model),
      full: parsed.provider === 'local' ? modelDisplayLabel(parsed.provider, parsed.model) : qualifiedModelLabel(parsed.provider, parsed.model),
      state: turnedDown.includes(parsed.provider) ? 'Key not accepted' : ready.includes(id) ? '' : parsed.provider !== 'local' ? 'Not connected' : local.models.some(model => model.id === parsed.model && model.is_downloading)
        ? `Downloading ${Math.floor(100 * (local.downloadProgress[parsed.model]?.progress ?? 0))}%` : 'download',
    }];
  }));

  let list = $state<HTMLElement | null>(null);
  /** The row on its way passes over the others. */
  let moving = $state<string | null>(null);
  /** The list keeps the height it had, so removing one row does not pull the buttons from under the pointer. */
  let most = $state(0);
  $effect.pre(() => { most = Math.max(untrack(() => most), rows.length); });

  /** A row that moves takes the keyboard with it. At either end only the other direction is left to press. */
  function move(id: string, delta: -1 | 1) {
    const index = ids.indexOf(id) + delta;
    moving = id;
    onmove(id, delta);
    const way = index === 0 ? 'later' : index === ids.length - 1 ? 'earlier' : delta < 0 ? 'earlier' : 'later';
    void tick().then(() => list?.children[index]?.querySelector<HTMLElement>(`[data-way="${way}"]`)?.focus({ preventScroll: true }));
  }
  /** Never on the next Remove, where one more Enter would drop that backup too. */
  function remove(id: string) {
    onremove(id);
    void tick().then(() => list?.focus({ preventScroll: true }));
  }
</script>

<Dialog {title} width={480} initialFocus={() => list} {restoreFocus} {onclose}
  {description}>
  <ol class="backups" tabindex="-1" aria-label="Backups, in order" style:--rows={most} bind:this={list}>
    {#each rows as row, index (row.id)}
      <li class:moving={moving === row.id} animate:flip={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }} in:menuPop out:fade={{ duration: motionMs(MOTION_MS.fast) }}>
        <span class="mark" aria-hidden="true">{@render mark(row.provider)}</span>
        <span class="text">
          <span class="service">{row.service}</span>
          <span class="model" title={row.model}>{row.model}</span>
        </span>
        {#if row.id === partner}<span class="ui-badge">Compared each time</span>{:else if row.state === 'download'}<button type="button" class="btn-ghost btn-compact" aria-label="Download {row.full}" onclick={() => local.onDownload(splitModelId(row.id)!.model)}>Download</button>
        {:else if row.state}<span class="ui-badge" class:ui-badge--warn={row.provider !== 'local'}>{row.state}</span>
        {:else if !automatic && row.service === main && row.provider !== 'local'}<span class="hint">Stops when {main} does</span>{/if}
        <span class="tools">
          <button class="icon-btn" type="button" data-way="earlier" disabled={index === 0} aria-label="Move {row.full} earlier" onclick={() => move(row.id, -1)}><Icon name="chevronUp" size={15} /></button>
          <button class="icon-btn" type="button" data-way="later" disabled={index === rows.length - 1} aria-label="Move {row.full} later" onclick={() => move(row.id, 1)}><Icon name="chevronDown" size={15} /></button>
          <button class="icon-btn" type="button" aria-label="Remove {row.full} from the backups" onclick={() => remove(row.id)}><Icon name="close" size={14} /></button>
        </span>
      </li>
    {:else}
      <li class="empty">No backups. If {doer} does not answer, {task === 'speech' ? 'dictation stops' : 'your words are typed as you said them'}.</li>
    {/each}
  </ol>
  {#snippet footer()}
    <button type="button" class="btn-ghost" onclick={onadd}>Add a backup</button>
    <button type="button" class="btn-primary" onclick={onclose}>Done</button>
  {/snippet}
</Dialog>

<style>
  /* A little wider than the words, so the hover shape of the last button is not cut off. */
  .backups { --row: 52px; position: relative; min-height: calc(var(--rows) * var(--row)); margin: 0 -8px; padding: 0 8px; overflow: hidden; outline: none; list-style: none; }
  .backups:focus-visible { border-radius: var(--r-sm); outline: 2px solid var(--focus); outline-offset: 4px; }
  /* Opaque, so a row that slides past another one hides it instead of mixing with its words. */
  li { position: relative; display: flex; align-items: center; gap: 10px; min-height: var(--row); padding: 6px 0; background: var(--bg-elev); }
  li.moving { z-index: 1; }
  li + :global(li)::before { content: ''; position: absolute; top: 0; left: 38px; right: 0; height: 1px; background: var(--line-soft); }
  .mark { display: grid; flex: none; place-items: center; width: 28px; height: 28px; color: var(--ink-soft); }
  .text { display: grid; flex: 1 1 auto; min-width: 0; }
  .service { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.35; }
  .model { overflow: hidden; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.4; text-overflow: ellipsis; white-space: nowrap; }
  .hint { flex: none; color: var(--ink-mute); font-size: var(--fs-small); }
  .tools { display: flex; flex: none; }
  .tools .icon-btn:disabled { opacity: 0.3; cursor: default; }
  .tools { margin-right: -6px; }
  .empty { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; }
</style>
