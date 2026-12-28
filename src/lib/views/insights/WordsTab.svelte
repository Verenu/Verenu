<script lang="ts">
  import { tick } from 'svelte';
  import Disclosure from '../../components/Disclosure.svelte';
  import EmptyState from '../../components/EmptyState.svelte';
  import Icon from '../../components/Icon.svelte';
  import { formatIpcError } from '../../stores';
  import { invoke } from '../../tauri';
  import { fmtPercent } from './analytics';
  import { fmtCompact, fmtNumber } from './helpers';
  import type { InsightsCorrection, InsightsPayload } from './types';

  let { data, contextName, onadded, details = $bindable(false) }: {
    data: InsightsPayload;
    contextName: (id: number) => string | null;
    /** The vocabulary changed, so the page has newer figures to read. */
    onadded: () => void;
    /** What cleanup changed, closed until asked for. */
    details?: boolean;
  } = $props();

  const SHORT_LIST = 5;
  let all = $state(false);
  let list = $state<HTMLElement | null>(null);

  const cleanup = $derived(data.cleanup);
  const hasText = $derived(cleanup.raw_words > 0);
  const change = $derived(hasText ? (cleanup.clean_words - cleanup.raw_words) / cleanup.raw_words : 0);
  const partial = $derived(cleanup.text_dictations !== undefined && cleanup.text_dictations < data.totals.total_transcriptions);
  const expired = $derived(partial && cleanup.text_dictations === 0);
  const fillers = $derived(data.fillers);
  const fillerMost = $derived(Math.max(1, ...fillers.top.map((filler) => filler.removed)));
  const words = $derived(data.words);
  const wordMost = $derived(Math.max(1, words.top[0]?.count ?? 0));
  const shown = $derived(all ? Infinity : SHORT_LIST);
  const vocabulary = $derived(data.vocabulary);
  const untracked = $derived(cleanup.activity_incomplete && cleanup.activity_tracked_dictations === 0);
  const atLeast = $derived(cleanup.activity_incomplete ? 'at least ' : '');

  const short = (n: number) => {
    if (n < 1_000_000) return fmtNumber(n);
    const { value, suffix } = fmtCompact(n);
    return `${value.replace(/\.0$/, '')}${suffix}`;
  };

  const keyOf = (item: InsightsCorrection) => `${item.context_id}:${item.wrong}:${item.correct}`;
  let states = $state<Record<string, 'saving' | 'added' | { error: string }>>({});
  // An added word stays in view as "Added" until the page is left, so the click has an answer.
  let kept = $state<InsightsCorrection[]>([]);
  const suggestions = $derived([
    ...vocabulary.suggestions,
    ...kept.filter((item) => !vocabulary.suggestions.some((other) => keyOf(other) === keyOf(item))),
  ]);

  async function add(item: InsightsCorrection) {
    const key = keyOf(item);
    if (states[key] === 'saving') return;
    states[key] = 'saving';
    try {
      await invoke<unknown>('create_dictionary_entry', { term: item.correct, mistake: item.wrong, contextId: item.context_id });
      kept = [...kept, item];
      states[key] = 'added';
      // The pressed button is gone, so the keyboard moves on to the next word.
      await tick();
      (list?.querySelector<HTMLElement>('button') ?? list)?.focus({ preventScroll: true });
      onadded();
    } catch (error) {
      states[key] = { error: formatIpcError(error, 'Could not add this word') };
    }
  }
</script>

{#snippet usedMost()}
  {#if vocabulary.used.length > 0}
    <section class="block" aria-labelledby="used-h">
      <h2 id="used-h">Vocabulary used most</h2>
      <ul class="used">
        {#each vocabulary.used as item (`${item.kind}:${item.text}`)}
          <li title={item.text}><span class="word">{item.text}</span><b class="ui-num">{fmtNumber(item.hits)}</b></li>
        {/each}
      </ul>
    </section>
  {/if}
{/snippet}

{#if suggestions.length > 0}
  <section class="block" aria-labelledby="suggest-h">
    <h2 id="suggest-h">Teach Verenu</h2>
    <ul class="suggestions" bind:this={list} tabindex="-1">
      {#each suggestions as item (keyOf(item))}
        {@const status = states[keyOf(item)]}
        {@const where = contextName(item.context_id)}
        <li>
          <span class="suggestion" title="You corrected this {fmtNumber(item.seen)} times{where ? `, in ${where}` : ''}">
            <span class="wrong">{item.wrong}</span> <Icon name="arrowRight" size={13} /> <b>{item.correct}</b>
            {#if typeof status === 'object'}<small class="failed" role="alert">{status.error}</small>{/if}
          </span>
          {#if status === 'added'}<span class="added" role="status"><Icon name="check" size={14} />Added</span>
          {:else}<button type="button" class="btn-ghost btn-compact" aria-disabled={status === 'saving'} aria-label={`Add ${item.correct} to vocabulary`} onclick={() => add(item)}>Add</button>{/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if expired}
  <EmptyState icon="history" title="The text from this period is gone" description="These dictations were deleted, by you or by your history limit." />
  {@render usedMost()}
{:else}
  <div class="pair">
    <section class="block" aria-labelledby="top-h">
      <h2 id="top-h">Said most</h2>
      {#if words.top.length > 0}
        <ol class="ranked">
          {#each words.top.slice(0, shown) as entry, i (entry.word)}
            <li>
              <span class="word" title={entry.word}>{entry.word}</span>
              <span class="rank-track" aria-hidden="true"><span class:strong={i === 0} style:width="{(entry.count / wordMost) * 100}%"></span></span>
              <span class="num">{fmtNumber(entry.count)}</span>
            </li>
          {/each}
        </ol>
      {:else}<p class="note">Not enough words yet.</p>{/if}
    </section>
    <section class="block" aria-labelledby="fillers-h">
      <h2 id="fillers-h">{fillers.removed > 0 ? `${fmtNumber(fillers.removed)} ${fillers.removed === 1 ? 'filler' : 'fillers'} removed` : 'Fillers'}</h2>
      {#if fillers.top.length > 0}
        <ul class="ranked">
          {#each fillers.top.slice(0, shown) as filler, i (filler.word)}
            <li title="{fmtNumber(filler.removed)} of {fmtNumber(filler.said)} removed">
              <span class="word">{filler.word}</span>
              <span class="rank-track" aria-hidden="true"><span class:strong={i === 0} style:width="{(filler.removed / fillerMost) * 100}%"></span></span>
              <span class="num">{fmtNumber(filler.removed)}</span>
            </li>
          {/each}
        </ul>
      {:else}<p class="note">None found.</p>{/if}
    </section>
  </div>

  {#if words.top.length > SHORT_LIST || fillers.top.length > SHORT_LIST}
    <button type="button" class="btn-quiet btn-compact more" aria-expanded={all} onclick={() => (all = !all)}>{all ? 'Show fewer' : 'Show more words'}</button>
  {/if}

  <Disclosure label="What cleanup changed" id="cleanup-changes" class="changes" bind:open={details}>
    <section class="block" aria-labelledby="cleanup-h">
      <h2 id="cleanup-h">
        {#if !hasText}Nothing to compare in this period yet{:else if change <= -0.005}Cleanup made your text {fmtPercent(-change)} shorter{:else if change >= 0.005}Cleanup made your text {fmtPercent(change)} longer{:else}Cleanup kept your text the same length{/if}
      </h2>
      {#if partial && hasText}<p class="note">From the {fmtNumber(cleanup.text_dictations ?? 0)} dictations whose text is still in your history.</p>{/if}
      <dl class="figure-row">
        <div><dt>Words changed</dt><dd class="ui-num">{hasText ? short(cleanup.edits_applied) : '–'}</dd></div>
        <div><dt>Vocabulary fixes</dt><dd class="ui-num">{#if untracked}–{:else}{#if atLeast}<small>{atLeast}</small>{/if}{short(cleanup.vocabulary_replacements)}{/if}</dd></div>
        <div><dt>Snippets</dt><dd class="ui-num">{#if untracked}–{:else}{#if atLeast}<small>{atLeast}</small>{/if}{short(cleanup.snippet_expansions)}{/if}</dd></div>
        <div><dt>Different words</dt><dd class="ui-num">{words.unique_words > 0 ? short(words.unique_words) : '–'}</dd></div>
      </dl>
    </section>
    {@render usedMost()}
  </Disclosure>
{/if}

<style>
  .suggestions, .ranked, .used { margin: 0; padding: 0; list-style: none; }
  .suggestions:focus { outline: none; }
  .suggestions li { display: flex; align-items: center; justify-content: space-between; gap: var(--s-3); min-height: 48px; }
  .suggestions li + li { border-top: 1px solid var(--line-soft); }
  .suggestion { min-width: 0; color: var(--ink-strong); font-size: var(--fs-body); overflow-wrap: anywhere; }
  .suggestion :global(svg) { display: inline-block; margin: 0 2px; vertical-align: -2px; color: var(--ink-faint); }
  .wrong { color: var(--ink-mute); }
  .suggestion b { font-weight: 600; }
  .failed { display: block; color: var(--danger); font-size: var(--fs-small); }
  .suggestions button { flex: 0 0 auto; }
  .added { display: inline-flex; align-items: center; gap: 5px; color: var(--success); font-size: var(--fs-small); font-weight: 500; }
  .num { color: var(--ink-mute); font-size: var(--fs-body); font-variant-numeric: tabular-nums; text-align: right; }
  .ranked li { display: grid; grid-template-columns: minmax(72px, 38%) minmax(0, 1fr) auto; align-items: center; gap: var(--s-3); min-height: 32px; }
  .word { min-width: 0; overflow: hidden; color: var(--ink-strong); font-size: var(--fs-body); text-overflow: ellipsis; white-space: nowrap; }
  .more { margin: var(--s-3) 0 0 calc(var(--s-3) * -1); }
  :global(.changes) { margin-top: var(--s-6); }
  :global(#cleanup-changes) { padding-top: var(--s-5); }
  .used { display: flex; flex-wrap: wrap; gap: var(--s-2) var(--s-6); }
  .used li { display: inline-flex; align-items: baseline; gap: 6px; max-width: 100%; }
  .used b { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
</style>
