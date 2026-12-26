<script lang="ts">
  import type { Snippet } from 'svelte';
  import RollingNumber from '../RollingNumber.svelte';

  let {
    value = $bindable(),
    label,
    ariaLabel = label,
    description = '',
    min,
    max,
    step,
    suffix = '',
    decimals = 0,
    ticks = [],
    disabled = false,
    sliderClass = 'setting-slider',
    valueClass = 'setting-slider-value',
    oninput,
    onchange,
    children,
  }: {
    value: number;
    label: string;
    ariaLabel?: string;
    description?: string;
    min: number;
    max: number;
    step: number;
    suffix?: string;
    decimals?: number;
    ticks?: string[];
    disabled?: boolean;
    sliderClass?: string;
    valueClass?: string;
    oninput?: () => void;
    onchange?: () => void;
    children?: Snippet;
  } = $props();

  const percent = $derived(((value - min) / (max - min)) * 100);
</script>

<div class="slider-field">
  <div class="slider-head">
    <div>
      <div class="label">{label}</div>
      {#if description}<div class="desc">{description}</div>{/if}
    </div>
    <span class="slider-value {valueClass}"><RollingNumber value={decimals ? value : Math.round(value)} {decimals} {suffix} /></span>
  </div>
  <input
    type="range"
    class="slider-input {sliderClass}"
    {min} {max} {step} {disabled}
    bind:value
    {oninput}
    {onchange}
    style:--pct={`${percent.toFixed(1)}%`}
    aria-label={ariaLabel}
  />
  {#if ticks.length}
    <div class="slider-ticks" aria-hidden="true">{#each ticks as tick}<span>{tick}</span>{/each}</div>
  {/if}
  {@render children?.()}
</div>

<style>
  .slider-field { width: 100%; }
  .slider-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 24px; }
  .slider-value {
    flex-shrink: 0;
    min-width: 44px;
    color: var(--ink-strong);
    font-family: var(--mono);
    font-size: 13px;
    font-weight: 500;
    text-align: right;
  }
  /* The input is taller than its track so the thumb is easy to grab. */
  .slider-input {
    -webkit-appearance: none;
    appearance: none;
    display: block;
    width: 100%;
    height: 20px;
    margin: 8px 0 0;
    border: 0;
    border-radius: 10px;
    background: linear-gradient(to right, var(--accent) var(--pct), var(--line-strong) var(--pct)) center / 100% 4px no-repeat;
    cursor: pointer;
  }
  .slider-input:disabled { cursor: not-allowed; }
  .slider-input:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .slider-input::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: 16px;
    height: 16px;
    border: 2px solid var(--accent);
    border-radius: 50%;
    background: var(--bg-elev);
    cursor: pointer;
    transition: transform var(--ui-duration-fast) var(--ui-ease-out);
  }
  .slider-input::-webkit-slider-thumb:hover { transform: scale(1.1); }
  .slider-input::-webkit-slider-thumb:active { transform: scale(1.15); }
  .slider-input:disabled::-webkit-slider-thumb { cursor: not-allowed; }
  .slider-input::-moz-range-thumb {
    width: 12px;
    height: 12px;
    border: 2px solid var(--accent);
    border-radius: 50%;
    background: var(--bg-elev);
    cursor: pointer;
  }
  .slider-ticks {
    display: flex;
    justify-content: space-between;
    color: var(--ink-mute);
    font-family: var(--mono);
    font-size: var(--fs-caption);
    user-select: none;
  }
  :global(.app[data-compact-nav='true']) .slider-input { height: 32px; margin-top: 4px; }
</style>
