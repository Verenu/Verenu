<script lang="ts">
  import { fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import Dropdown from '../../components/Dropdown.svelte';
  import Icon from '../../components/Icon.svelte';
  import { MOTION_MS, motionMs } from '../../motion';
  import { fmtDayLong, fmtNumber, parseLocalDay } from './helpers';
  import { setTypingWpm, typing, TYPING_DEFAULT, TYPING_MAX, TYPING_MIN } from './session.svelte';
  import { fmtChange, fmtSpokenDuration, savedAgainstTyping } from './story';
  import type { InsightsPayload } from './types';

  let { data, contextName = null }: { data: InsightsPayload; contextName?: string | null } = $props();

  let open = $state(false);
  let slider = $state<HTMLInputElement | null>(null);
  $effect(() => { if (open) slider?.focus(); });

  const words = $derived(data.totals.words_in_range);
  const saved = $derived(savedAgainstTyping(data, typing.wpm));
  const change = $derived(data.range_days > 0 ? fmtChange(words, data.totals.words_prev_range) : null);
  const since = $derived.by(() => {
    const started = data.history_started_on ? parseLocalDay(data.history_started_on) : null;
    if (!started || Number.isNaN(started.getTime())) return '';
    return started.toLocaleDateString([], {
      month: 'long', day: 'numeric', ...(started.getFullYear() === new Date().getFullYear() ? {} : { year: 'numeric' as const }),
    });
  });
  const where = $derived(contextName ? ` in ${contextName}` : '');
  const when = $derived(data.range_days > 0 ? ` in the last ${data.range_days} days` : since ? ` since ${since}` : '');
  const lastActive = $derived([...data.streak_daily].reverse().find((day) => day.words > 0));
</script>

<div class="recap">
  {#if words > 0}
    <p class="recap-line">
      <!-- Each clause keeps to its own line when there is room for it. -->
      <span>You spoke <b>{fmtNumber(words)} {words === 1 ? 'word' : 'words'}</b>{where}{when}{saved >= 60_000 ? ',' : '.'}</span>{#if saved >= 60_000}{' '}<span>and saved about <b>{fmtSpokenDuration(saved)}</b> of typing.</span>{/if}
    </p>
    <div class="recap-notes">
      {#if change}
        <span class="recap-change">
          {#if change.direction !== 'same'}<Icon name={change.direction === 'up' ? 'arrowUp' : 'arrowDown'} size={13} stroke={2.25} />{/if}
          <span>{change.direction === 'same' ? 'The same as' : `${change.text} ${change.text.endsWith('×') ? 'the words of' : change.direction === 'up' ? 'more than' : 'less than'}`} the {data.range_days} days before</span>
        </span>
      {/if}
      {#if saved >= 60_000}<span class="recap-typing">
        Compared with typing at
        <Dropdown bind:open closeSelector=".typing-speed">
          <span class="ui-dropdown typing-speed">
            <button type="button" class="typing-button" aria-expanded={open} aria-haspopup="dialog" onclick={() => (open = !open)}>
              {typing.wpm} words a minute<Icon name="chevronDown" size={13} />
            </button>
            {#if open}
              <div class="ui-dropdown-menu typing-panel" role="dialog" aria-label="Your typing speed" in:fly={{ y: 5, duration: motionMs(MOTION_MS.fast), easing: expoOut }} out:fly={{ y: 3, duration: motionMs(110), easing: expoOut }}>
                <div class="typing-head"><span>Your typing speed</span><b class="ui-num">{typing.wpm}</b></div>
                <input
                  bind:this={slider}
                  type="range"
                  min={TYPING_MIN}
                  max={TYPING_MAX}
                  step="1"
                  value={typing.wpm}
                  style:--pct="{((typing.wpm - TYPING_MIN) / (TYPING_MAX - TYPING_MIN)) * 100}%"
                  aria-label="Typing speed in words a minute"
                  oninput={(event) => setTypingWpm(event.currentTarget.valueAsNumber)}
                />
                <p>Most people type about {TYPING_DEFAULT}. Time saved is an estimate: typing the finished text, minus the time you spent speaking.</p>
              </div>
            {/if}
          </span>
        </Dropdown>
      </span>{/if}
    </div>
  {:else}
    <p class="recap-line">Nothing dictated{where}{when}.</p>
    <div class="recap-notes">
      {#if lastActive}<span>Your last dictation{where} was on {fmtDayLong(lastActive.day)}. Pick a longer range to see it.</span>
      {:else}<span>Pick a longer range to see older dictations.</span>{/if}
    </div>
  {/if}
</div>

<style>
  .recap { margin-bottom: var(--s-6); }
  .recap-line { margin: 0; color: var(--ink-mute); font-size: 26px; font-weight: 500; line-height: 1.3; letter-spacing: -0.02em; text-wrap: pretty; overflow-wrap: anywhere; }
  .recap-line span { display: inline-block; max-width: 100%; }
  .recap-line b { color: var(--ink); font-weight: 600; font-variant-numeric: tabular-nums; }
  .recap-notes { display: flex; flex-wrap: wrap; align-items: center; gap: 4px var(--s-5); margin-top: var(--s-3); color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.6; }
  .recap-change { display: inline-flex; align-items: center; gap: 5px; color: var(--ink-soft); font-weight: 500; }
  .typing-speed { display: inline-block; }
  .typing-button { display: inline-flex; align-items: center; gap: 3px; min-height: 24px; margin: 0 -4px; padding: 0 4px; border: 0; border-radius: var(--r-xs); background: transparent; color: var(--ink-soft); font: inherit; font-weight: 500; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  @media (hover: hover) { .typing-button:hover { background: var(--control-hover); color: var(--ink-strong); } }
  .typing-button[aria-expanded='true'] { background: var(--control-hover); color: var(--ink-strong); }
  .typing-button:focus-visible { outline: 2px solid var(--accent); outline-offset: 0; }
  .typing-panel { left: 0; right: auto; width: 268px; max-width: calc(100cqw - 8px); padding: var(--s-3) var(--s-4) var(--s-4); }
  .typing-head { display: flex; align-items: baseline; justify-content: space-between; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .typing-head b { font-size: var(--fs-heading); font-weight: 600; }
  .typing-panel p { margin: var(--s-3) 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; text-wrap: pretty; }
  input { -webkit-appearance: none; appearance: none; display: block; width: 100%; height: 20px; margin: var(--s-2) 0 0; background: linear-gradient(to right, var(--accent) var(--pct), var(--line-strong) var(--pct)) center / 100% 4px no-repeat; border-radius: 2px; outline: none; cursor: pointer; }
  input::-webkit-slider-thumb { -webkit-appearance: none; appearance: none; width: 16px; height: 16px; border: 2px solid var(--accent); border-radius: 50%; background: var(--bg-elev); }
  input:focus-visible::-webkit-slider-thumb { outline: 2px solid var(--accent); outline-offset: 2px; }
  @container insights (max-width: 520px) {
    .recap-line { font-size: 22px; }
    /* The button can start mid-line, so the panel lines up with the notes instead. */
    .recap-notes { position: relative; }
    .typing-speed.typing-speed { position: static; }
  }
  @container insights (max-width: 620px) { .recap-line span { display: inline; } }
  :global(.app[data-android='true']) .typing-button { min-height: 40px; }
</style>
