<script lang="ts">
  import { onMount } from 'svelte';
  import { fade, fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import Icon from './lib/components/Icon.svelte';
  import Disclosure from './lib/components/Disclosure.svelte';
  import UpdateProgressBar from './lib/components/UpdateProgressBar.svelte';
  import { feedbackUrl } from './lib/feedback';
  import type { icons } from './lib/icons';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx } from './lib/motion';
  import { openExternal } from './lib/openExternal';
  import { invoke } from './lib/tauri';
  import { currentStep, failureText, stepShare, STEPS, type UpdateSnapshot } from './lib/updateStatus';

  const POLL_MS = 150;
  const RELEASES = 'https://github.com/Verenu/Verenu/releases';

  let status = $state<UpdateSnapshot | null>(null);
  let step = $state(0);
  let busy = $state(false);
  let actionError = $state('');
  let detailsOpen = $state(false);
  let copied = $state(false);

  const stage = $derived(status?.stage ?? 'working');
  const failure = $derived(status?.failure ?? null);
  const problem = $derived(failure ? failureText(failure, status?.version ?? '') : null);
  const share = $derived(stage === 'done' ? 1 : stepShare(status?.progress ?? null));
  const report = $derived(failure ? `Verenu ${status?.version}\n${failure.kind}: ${failure.detail}` : '');
  const headIcon = $derived<keyof typeof icons>(stage === 'failed' ? 'warning' : stage === 'restored' ? 'history' : stage === 'done' ? 'success' : 'disk');
  const swap = { y: motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.base), easing: expoOut };

  async function refresh() {
    try {
      const next = await invoke<UpdateSnapshot>('update_status');
      // The steps only move forward, also when the database revisits one.
      step = next.stage === 'done' ? STEPS.length : Math.max(step, currentStep(next.progress));
      status = next;
    } catch (error) {
      console.error('Could not read the update status:', error);
    }
  }

  async function act(command: string) {
    if (busy) return;
    busy = true;
    actionError = '';
    try {
      await invoke(command);
      if (command === 'update_status_retry') { step = 0; detailsOpen = false; }
    } catch (error) {
      actionError = typeof error === 'string' ? error : 'That did not work. Try again.';
    }
    await refresh();
    busy = false;
  }

  async function copyDetails() {
    try {
      await navigator.clipboard.writeText(report);
      copied = true;
      setTimeout(() => { copied = false; }, 2000);
    } catch { /* The text can still be selected. */ }
  }

  function sendReport() {
    const url = feedbackUrl(status?.version ?? '');
    if (url) void openExternal(url);
    detailsOpen = true;
  }

  onMount(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    const poll = async () => {
      await refresh();
      if (!stopped) timer = setTimeout(poll, POLL_MS);
    };
    void poll().then(() => {
      // Shown once there is something to look at, so the window never opens blank.
      // Not requestAnimationFrame: a hidden window gets no frames.
      setTimeout(() => { void invoke('update_status_ready').catch(() => {}); }, 30);
    });
    return () => { stopped = true; clearTimeout(timer); };
  });
</script>

{#snippet safe(text: string)}
  <p class="safe"><Icon name="shield" size={15} /><span>{text}</span></p>
{/snippet}

<main data-tauri-drag-region data-stage={stage}>
  {#if status}
    {#key stage === 'done' ? 'working' : stage}
      <section in:fly={swap} data-tauri-drag-region>
        <span class="badge" class:bad={stage === 'failed'} class:good={stage === 'done'}>
          {#key headIcon}<span in:fade={{ duration: motionMs(MOTION_MS.fast) }}><Icon name={headIcon} size={20} /></span>{/key}
        </span>

        {#if stage === 'working' || stage === 'done'}
          <h1 aria-live="polite">{stage === 'done' ? 'All set. Opening Verenu…' : 'Getting your data ready'}</h1>
          <p class="lead">
            {status.interrupted
              ? 'The last start was cut short, so Verenu is carrying on where it stopped.'
              : 'This version keeps your data in a new way. It happens once.'}
          </p>
          <ol>
            {#each STEPS as label, index}
              {@const done = index < step}
              {@const active = index === step && stage === 'working'}
              <li class:done class:active aria-current={active ? 'step' : undefined}>
                <span class="mark">
                  {#if done}<span class="tick" in:fade={{ duration: motionMs(MOTION_MS.fast) }}><Icon name="check" size={11} stroke={3} /></span>{/if}
                </span>
                <span class="label">{label}{#if done}<span class="sr-only"> (done)</span>{/if}</span>
                {#if active && share !== null}<span class="share">{Math.floor(share * 100)}%</span>{/if}
              </li>
            {/each}
          </ol>
          <UpdateProgressBar value={share} label={STEPS[Math.min(step, STEPS.length - 1)] ?? ''} />
          {@render safe(step === 0 ? 'Your dictations are safe. They are copied first.' : 'Your dictations are safe. A copy is on this computer.')}
        {:else if stage === 'failed' && problem}
          <h1 role="alert">{problem.title}</h1>
          <p class="lead">{problem.text}</p>
          {@render safe(problem.safe)}
          {#if actionError}<p class="error" role="alert">{actionError}</p>{/if}
          <div class="actions">
            {#if failure?.kind === 'newer'}
              <button type="button" class="btn-primary" onclick={() => void openExternal(RELEASES)}>Get the newest version</button>
            {:else if failure?.kind === 'damaged' && !failure.copyIsIntact}
              <button type="button" class="btn-primary" disabled={busy} onclick={() => void act('update_status_start_empty')}>Start empty</button>
              <button type="button" class="btn-ghost" disabled={busy} onclick={() => void act('update_status_retry')}>Try again</button>
            {:else if failure?.kind === 'damaged'}
              <button type="button" class="btn-primary" disabled={busy} onclick={() => void act('update_status_restore')}>Restore my data</button>
              <button type="button" class="btn-ghost" disabled={busy} onclick={() => void act('update_status_start_empty')}>Start empty</button>
            {:else}
              <button type="button" class="btn-primary" disabled={busy} onclick={() => void act('update_status_retry')}>Try again</button>
              {#if failure?.canRestore}
                <button type="button" class="btn-ghost" disabled={busy} onclick={() => void act('update_status_restore')}>Restore my data</button>
              {/if}
            {/if}
            <button type="button" class="btn-quiet" onclick={sendReport}>Send a report</button>
            <button type="button" class="btn-quiet" onclick={() => void act('update_status_quit')}>Quit</button>
          </div>
          <Disclosure label="Details for a report" id="update-details" bind:open={detailsOpen}>
            <div class="details">
              <pre>{report}</pre>
              <button type="button" class="btn-ghost btn-compact" onclick={() => void copyDetails()}><Icon name={copied ? 'check' : 'copy'} size={13} />{copied ? 'Copied' : 'Copy'}</button>
            </div>
          </Disclosure>
        {:else}
          <h1 aria-live="polite">Your data is back as it was</h1>
          <p class="lead">
            {status.canOpenPrevious
              ? `Open the version you had before, or let Verenu ${status.version} try once more.`
              : `Verenu ${status.version} needs the new format to open. Try once more, or install the version you had before.`}
          </p>
          {@render safe('Your dictations are exactly as they were before the update.')}
          {#if actionError}<p class="error" role="alert">{actionError}</p>{/if}
          <div class="actions">
            {#if status.canOpenPrevious}
              <button type="button" class="btn-primary" disabled={busy} onclick={() => void act('update_status_open_previous')}>Open the previous version</button>
              <button type="button" class="btn-ghost" disabled={busy} onclick={() => void act('update_status_retry')}>Try again</button>
            {:else}
              <button type="button" class="btn-primary" disabled={busy} onclick={() => void act('update_status_retry')}>Try again</button>
              <button type="button" class="btn-ghost" onclick={() => void openExternal(RELEASES)}>Get an older version</button>
            {/if}
            <button type="button" class="btn-quiet" onclick={() => void act('update_status_quit')}>Quit</button>
          </div>
        {/if}
      </section>
    {/key}
  {/if}
</main>

<style>
  :global(html), :global(body) { margin: 0; height: 100%; background: var(--paper); }
  :global(#update-root) { height: 100%; }
  :global(*) { box-sizing: border-box; }

  main {
    display: flex;
    flex-direction: column;
    justify-content: center;
    height: 100%;
    padding: var(--s-6) var(--s-8);
    overflow-y: auto;
    border: 1px solid var(--line);
    background: var(--paper);
    color: var(--ink);
    font-family: var(--sans);
    font-size: var(--fs-body);
    line-height: 1.5;
    cursor: default;
    user-select: none;
    -webkit-user-select: none;
  }

  .badge {
    display: inline-grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--r-md);
    background: var(--voice-soft);
    color: var(--voice);
    transition: background-color var(--ui-duration-base) var(--ui-ease-out), color var(--ui-duration-base) var(--ui-ease-out);
  }
  .badge.good { background: var(--success-bg); color: var(--success); }
  .badge.bad { background: var(--warning-bg); color: var(--warning); }

  h1 { margin: var(--s-4) 0 0; font-size: var(--fs-heading); font-weight: 600; letter-spacing: -0.01em; line-height: 1.3; }
  .lead { margin: var(--s-1) 0 0; color: var(--ink-soft); text-wrap: pretty; }

  ol { display: grid; gap: var(--s-2); margin: var(--s-5) 0 var(--s-4); padding: 0; list-style: none; }
  li { display: flex; align-items: center; gap: 10px; color: var(--ink-mute); transition: color var(--ui-duration-base) var(--ui-ease-out); }
  li.active { color: var(--ink); font-weight: 500; }
  li.done { color: var(--ink-soft); }
  .mark {
    display: grid;
    flex: 0 0 18px;
    place-items: center;
    height: 18px;
    border: 1.5px solid var(--line-strong);
    border-radius: 50%;
    color: var(--paper);
    transition: background-color var(--ui-duration-base) var(--ui-ease-out), border-color var(--ui-duration-base) var(--ui-ease-out);
  }
  .active .mark { border-color: var(--voice); }
  .done .mark { border-color: var(--success); background: var(--success); }
  .share { margin-left: auto; color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; font-variant-numeric: tabular-nums; }

  .safe { display: flex; align-items: flex-start; gap: var(--s-2); margin: var(--s-4) 0 0; color: var(--ink-soft); font-size: var(--fs-small); }
  .safe :global(svg) { margin-top: 2px; color: var(--success); }
  .error { margin: var(--s-3) 0 0; color: var(--danger); font-size: var(--fs-small); }

  .actions { display: flex; flex-wrap: wrap; gap: var(--s-2); margin: var(--s-5) 0 var(--s-2); }

  .details { display: flex; align-items: flex-start; gap: var(--s-2); padding-top: var(--s-1); }
  pre {
    flex: 1;
    min-width: 0;
    max-height: 90px;
    margin: 0;
    padding: var(--s-2) 10px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: var(--r-sm);
    background: var(--paper-2);
    color: var(--ink-soft);
    font-family: var(--mono);
    font-size: var(--fs-caption);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
  }
</style>
