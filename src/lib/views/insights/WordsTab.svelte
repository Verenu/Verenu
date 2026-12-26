<script lang="ts">
  import EmptyState from '../../components/EmptyState.svelte';
  import Icon from '../../components/Icon.svelte';
  import { formatIpcError } from '../../stores';
  import { invoke } from '../../tauri';
  import { fmtPercent } from './analytics';
  import { fmtCompact, fmtNumber } from './helpers';
  import type { InsightsCorrection, InsightsPayload } from './types';

  let { data, contextName, onadded }: {
    data: InsightsPayload;
    contextName: (id: number) => string | null;
    /** The vocabulary changed, so the page has newer figures to read. */
    onadded: () => void;
  } = $props();

  const cleanup = $derived(data.cleanup);
  const hasText = $derived(cleanup.raw_words > 0);
  const change = $derived(hasText ? (cleanup.clean_words - cleanup.raw_words) / cleanup.raw_words : 0);
  const most = $derived(Math.max(1, cleanup.raw_words, cleanup.clean_words));
  const partial = $derived(cleanup.text_dictations !== undefined && cleanup.text_dictations < data.totals.total_transcriptions);
  const expired = $derived(partial && cleanup.text_dictations === 0);
  const fillers = $derived(data.fillers);
  const fillerMost = $derived(Math.max(1, ...fillers.top.map((filler) => filler.said)));
  const words = $derived(data.words);
  const wordMost = $derived(Math.max(1, words.top[0]?.count ?? 0));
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
    states[key] = 'saving';
    try {
      await invoke<unknown>('create_dictionary_entry', { term: item.correct, mistake: item.wrong, contextId: item.context_id });
      kept = [...kept, item];
      states[key] = 'added';
      onadded();
    } catch (error) {
      states[key] = { error: formatIpcError(error, 'Could not add this word') };
    }
  }
</script>

{#if expired}
  <div class="ui-card"><EmptyState icon="history" title="The text from this period is gone" description="These dictations were deleted, by you or by your history limit. The counts above stay." /></div>
{:else}
<section class="ui-card pad" aria-labelledby="cleanup-h">
  <h2 class="ui-group-title" id="cleanup-h">
    {#if !hasText}What clean-up does{:else if change <= -0.005}Clean-up made your text {fmtPercent(-change)} shorter{:else if change >= 0.005}Clean-up made your text {fmtPercent(change)} longer{:else}Clean-up kept your text the same length{/if}
  </h2>
  {#if hasText}
    <p class="ui-group-desc">{#if partial}From the {fmtNumber(cleanup.text_dictations ?? 0)} dictations whose text is still in your history.{:else}What you said, next to what Verenu wrote.{/if}</p>
    <dl class="compare">
      <div><dt>You said</dt><dd class="rank-track" aria-hidden="true"><span style:width="{(cleanup.raw_words / most) * 100}%"></span></dd><dd class="num">{fmtNumber(cleanup.raw_words)}</dd></div>
      <div><dt>Verenu wrote</dt><dd class="rank-track" aria-hidden="true"><span class="strong" style:width="{(cleanup.clean_words / most) * 100}%"></span></dd><dd class="num">{fmtNumber(cleanup.clean_words)}</dd></div>
    </dl>
  {:else}
    <p class="ui-group-desc">Nothing to compare in this period yet.</p>
  {/if}
  <dl class="figure-row">
    <div><dt>Words changed</dt><dd class="ui-num">{hasText ? short(cleanup.edits_applied) : '–'}</dd></div>
    <div><dt>Vocabulary fixes</dt><dd class="ui-num">{#if untracked}–{:else}{#if atLeast}<small>{atLeast}</small>{/if}{short(cleanup.vocabulary_replacements)}{/if}</dd></div>
    <div><dt>Snippets expanded</dt><dd class="ui-num">{#if untracked}–{:else}{#if atLeast}<small>{atLeast}</small>{/if}{short(cleanup.snippet_expansions)}{/if}</dd></div>
  </dl>
</section>

{/if}

{#if suggestions.length > 0}
  <section class="ui-card" aria-labelledby="suggest-h">
    <div class="pad section-head">
      <h2 class="ui-group-title" id="suggest-h">You keep correcting these</h2>
      <p class="ui-group-desc">Add one to your vocabulary and Verenu fixes it for you.</p>
    </div>
    <ul class="suggestions">
      {#each suggestions as item (keyOf(item))}
        {@const status = states[keyOf(item)]}
        {@const where = contextName(item.context_id)}
        <li>
          <span class="suggestion">
            <s>{item.wrong}</s> <Icon name="arrowRight" size={13} /> <b>{item.correct}</b>
            <small>{fmtNumber(item.seen)} times{where ? `, in ${where}` : ''}</small>
            {#if typeof status === 'object'}<small class="failed" role="alert">{status.error}</small>{/if}
          </span>
          {#if status === 'added'}<span class="added" role="status"><Icon name="check" size={14} />Added</span>
          {:else}<button type="button" class="btn-ghost btn-compact" disabled={status === 'saving'} aria-label={`Add ${item.correct} to vocabulary`} onclick={() => add(item)}>Add</button>{/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if !expired}
<div class="ui-card split">
  <section aria-labelledby="top-h">
    <h2 class="ui-group-title" id="top-h">Words you use most</h2>
    <p class="ui-group-desc">Everyday words like "the" are left out.</p>
    {#if words.top.length > 0}
      <ol class="ranked">
        {#each words.top.slice(0, 10) as entry, i (entry.word)}
          <li>
            <span class="word" title={entry.word}>{entry.word}</span>
            <span class="rank-track" aria-hidden="true"><span class:strong={i === 0} style:width="{(entry.count / wordMost) * 100}%"></span></span>
            <span class="num">{fmtNumber(entry.count)}</span>
          </li>
        {/each}
      </ol>
    {:else}<p class="note">Not enough words yet.</p>{/if}
  </section>
  <section aria-labelledby="fillers-h">
    <h2 class="ui-group-title" id="fillers-h">{fillers.removed > 0 ? `${fmtNumber(fillers.removed)} filler ${fillers.removed === 1 ? 'word' : 'words'} removed` : 'Filler words'}</h2>
    <p class="ui-group-desc">English only. Your speech model may skip some.</p>
    {#if fillers.top.length > 0}
      <ul class="ranked">
        {#each fillers.top as filler (filler.word)}
          <li title="{fmtNumber(filler.removed)} of {fmtNumber(filler.said)} removed">
            <span class="word">{filler.word}</span>
            <span class="rank-track" aria-hidden="true">
              <span style:width="{(filler.said / fillerMost) * 100}%"></span>
              <span class="strong" style:width="{(filler.removed / fillerMost) * 100}%"></span>
            </span>
            <span class="num">{fmtNumber(filler.removed)}<small> of {fmtNumber(filler.said)}</small></span>
          </li>
        {/each}
      </ul>
      <p class="key" aria-hidden="true"><i class="strong"></i>Removed<i></i>Kept</p>
    {:else}<p class="note">None found in this period.</p>{/if}
  </section>
</div>

{/if}

<section class="ui-card pad" aria-labelledby="range-h">
  <h2 class="ui-group-title" id="range-h">Your vocabulary</h2>
  <dl class="figure-row">
    {#if !expired}<div><dt>Different words</dt><dd class="ui-num">{words.unique_words > 0 ? short(words.unique_words) : '–'}</dd></div>
    <div><dt>Average word</dt><dd class="ui-num">{#if words.avg_word_length > 0}{words.avg_word_length.toFixed(1)}<small>letters</small>{:else}–{/if}</dd></div>{/if}
    <div><dt>Terms you taught it</dt><dd class="ui-num">{fmtNumber(vocabulary.terms)}{#if vocabulary.added_in_range > 0}<small>{fmtNumber(vocabulary.added_in_range)} new</small>{/if}</dd></div>
    {#if !expired}<div class="longest"><dt>Longest word</dt><dd title={words.longest_word}>{words.longest_word ?? '–'}</dd></div>{/if}
  </dl>
  {#if vocabulary.used.length > 0}
    <div class="used">
      <h3>Used most in this period</h3>
      <ul>
        {#each vocabulary.used as item (`${item.kind}:${item.text}`)}
          <li title={item.text}><Icon name={item.kind === 'snippet' ? 'scissors' : 'book'} size={13} /><span class="word">{item.text}</span><b class="ui-num">{fmtNumber(item.hits)}</b></li>
        {/each}
      </ul>
    </div>
  {/if}
</section>

<style>
  .compare { display: grid; gap: var(--s-2); margin: var(--s-4) 0 0; }
  .compare > div { display: grid; grid-template-columns: 82px minmax(0, 1fr) auto; align-items: center; gap: var(--s-3); }
  .compare dt { color: var(--ink-mute); font-size: var(--fs-small); }
  .compare dd { margin: 0; }
  .compare .num { font-weight: 600; color: var(--ink-strong); }
  .num { text-align: right; font-size: var(--fs-body); font-variant-numeric: tabular-nums; }
  .section-head { padding-bottom: var(--s-2); }
  .suggestions, .ranked, .used ul { margin: 0; padding: 0; list-style: none; }
  .suggestions li { display: flex; align-items: center; justify-content: space-between; gap: var(--s-3); margin-left: var(--s-5); padding: 10px var(--s-5) 10px 0; border-top: 1px solid var(--line-soft); }
  .suggestion { min-width: 0; color: var(--ink-strong); font-size: var(--fs-body); overflow-wrap: anywhere; }
  .suggestion :global(svg) { display: inline-block; margin: 0 2px; vertical-align: -2px; color: var(--ink-faint); }
  .suggestion s { color: var(--ink-mute); text-decoration-color: var(--ink-faint); }
  .suggestion b { font-weight: 600; }
  .suggestion small { display: block; color: var(--ink-mute); font-size: var(--fs-small); }
  .suggestion .failed { color: var(--danger); }
  .suggestions button { flex: 0 0 auto; }
  .added { display: inline-flex; align-items: center; gap: 5px; color: var(--success); font-size: var(--fs-small); font-weight: 500; }
  .split { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .split > section { min-width: 0; padding: var(--s-4) var(--s-5); }
  .split > section + section { border-left: 1px solid var(--line-soft); }
  .ranked { display: grid; gap: 1px; margin-top: var(--s-3); }
  .ranked li { display: grid; grid-template-columns: minmax(72px, 38%) minmax(0, 1fr) auto; align-items: center; gap: var(--s-3); min-height: 28px; }
  .word { min-width: 0; overflow: hidden; color: var(--ink-strong); font-size: var(--fs-body); text-overflow: ellipsis; white-space: nowrap; }
  .ranked small { margin-left: 3px; color: var(--ink-mute); font-size: var(--fs-small); }
  .key { display: flex; flex-wrap: wrap; align-items: center; gap: 2px 6px; margin: var(--s-3) 0 0; color: var(--ink-mute); font-size: var(--fs-caption); }
  .key i { width: 8px; height: 8px; border-radius: 2px; background: var(--line-strong); }
  .key i.strong { background: var(--voice); }
  .key i:last-of-type { margin-left: 10px; }
  .note { margin: var(--s-4) 0 0; color: var(--ink-mute); font-size: var(--fs-small); }
  .longest { min-width: 0; }
  dl.figure-row .longest dd { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .used { margin-top: var(--s-4); padding-top: var(--s-4); border-top: 1px solid var(--line-soft); }
  .used h3 { margin: 0 0 var(--s-2); color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; }
  .used ul { display: flex; flex-wrap: wrap; gap: 6px; }
  .used li { display: inline-flex; align-items: center; gap: 6px; max-width: 100%; padding: 4px 10px; border-radius: var(--r-xs); background: var(--paper-2); color: var(--ink-mute); }
  .used .word { font-size: var(--fs-small); }
  .used b { font-size: var(--fs-small); font-weight: 500; }
  @container insights (max-width: 760px) {
    .split { grid-template-columns: minmax(0, 1fr); }
    .split > section + section { border-top: 1px solid var(--line-soft); border-left: 0; }
  }
  @container insights (max-width: 520px) {
    .split > section { padding: var(--s-4); }
    .suggestions li { margin-left: var(--s-4); padding-right: var(--s-4); }
  }
</style>
