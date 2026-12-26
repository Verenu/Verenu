<script lang="ts">
  import Disclosure from '../Disclosure.svelte';
  import Group from '../Group.svelte';
  import Row from '../Row.svelte';
  import ConfirmDialog from '../settings/ConfirmDialog.svelte';
  import ProblemList from './ProblemList.svelte';
  import RunList from './RunList.svelte';
  import VerdictCard from './VerdictCard.svelte';
  import { typicalRun, type DiagnosticsView, type ProblemAction } from '../../diagnosticsProblems';
  import type { FindingView } from '../../diagnosticsInsights';

  let { view, now, onaction, onrun, onnavigate, ondownload, onclear }: {
    view: DiagnosticsView;
    now: number;
    onaction: (action: ProblemAction) => void;
    onrun: (id: string) => void;
    onnavigate: (view: FindingView) => void;
    ondownload: (format: 'json' | 'text') => void;
    onclear: () => void;
  } = $props();

  let confirmClear = $state(false);
  const current = $derived(view.problems.filter((problem) => problem.current));
  const fixed = $derived(view.problems.filter((problem) => problem.fixed));
  const earlier = $derived(view.problems.filter((problem) => !problem.current && !problem.fixed));
</script>

<div data-setting-target="developer-overview">
  <VerdictCard verdict={view.verdict} runs={view.runs} />

  {#if current.length}
    <Group title={current.length === 1 ? 'What is wrong' : `What is wrong (${current.length})`} target="developer-latest-failures">
      <ProblemList problems={current} {now} {onaction} />
    </Group>
  {/if}

  {#if view.runs.length}
    <Group title="Latest dictations">
      {#snippet actions()}{#if view.runs.length > 5}<button type="button" class="btn-quiet btn-compact" onclick={() => onnavigate('dictations')}>Show all {view.runs.length}</button>{/if}{/snippet}
      <RunList runs={view.runs.slice(0, 5)} typical={typicalRun(view.runs)} selected={null} onselect={(id) => id && onrun(id)} />
    </Group>
  {/if}

  {#if fixed.length}
    <Group title="Fixed itself" description="Dictation has worked since.">
      <ProblemList problems={fixed} {now} {onaction} />
    </Group>
  {/if}

  {#if earlier.length}
    <Group title="Earlier problems">
      <ProblemList problems={earlier} {now} {onaction} />
    </Group>
  {/if}

  {#if view.notes.length}
    <Group title="Worth knowing">
      <div class="notes">
        <Disclosure label="{view.notes.length} {view.notes.length === 1 ? 'measurement' : 'measurements'}, nothing to fix" id="developer-notes">
          <ul>
            {#each view.notes as note (note.id)}
              <li><button type="button" onclick={() => onnavigate(note.view)}><strong>{note.title}</strong><span>{note.metric}</span><p>{note.detail}</p></button></li>
            {/each}
          </ul>
        </Disclosure>
      </div>
    </Group>
  {/if}

  <Group title="Save to a file">
    <Row label="Logs" description="A text file in Downloads." target="developer-download-logs">
      <button type="button" class="btn-ghost btn-compact" onclick={() => ondownload('text')}>Download logs</button>
    </Row>
    <Row label="Everything" description="Logs, timing, failures, and resources as one JSON file.">
      <button type="button" class="btn-ghost btn-compact" onclick={() => ondownload('json')}>Download bundle</button>
    </Row>
    <Row label="Start over" description="Forget the failures, timing, and logs shown on this page.">
      <button type="button" class="btn-ghost btn-compact" onclick={() => (confirmClear = true)}>Clear</button>
    </Row>
  </Group>
</div>

{#if confirmClear}
  <ConfirmDialog
    title="Clear diagnostics?"
    body="This forgets the failures, timing, and logs collected since Verenu started. Your dictations and settings stay."
    confirmLabel="Clear"
    danger
    oncancel={() => (confirmClear = false)}
    onconfirm={() => { confirmClear = false; onclear(); }}
  />
{/if}

<style>
  .notes { padding: 8px var(--s-4); }
  ul { list-style: none; margin: 0; padding: 0; }
  li button { background: transparent; border: 0; border-radius: var(--r-sm); color: inherit; cursor: pointer; display: grid; font: inherit; gap: 2px 12px; grid-template-columns: minmax(0, 1fr) auto; margin: 0 -8px; padding: 8px; text-align: left; width: calc(100% + 16px); }
  li button:hover { background: var(--control-hover); }
  li button:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  li strong { color: var(--ink-strong); font-size: 13px; font-weight: 500; overflow-wrap: anywhere; }
  li span { color: var(--ink-soft); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  li p { color: var(--ink-mute); font-size: var(--fs-small); grid-column: 1 / -1; line-height: 1.45; margin: 0; overflow-wrap: anywhere; }
</style>
