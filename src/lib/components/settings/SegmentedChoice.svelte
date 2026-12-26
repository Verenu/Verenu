<script lang="ts" generics="T extends string">
  let {
    value,
    options,
    label,
    disabled = false,
    onchange,
  }: {
    value: T;
    options: { value: T; label: string }[];
    label: string;
    disabled?: boolean;
    onchange: (value: T) => void;
  } = $props();

  let group = $state<HTMLElement | null>(null);
  const index = $derived(options.findIndex((option) => option.value === value));

  function choose(next: T) {
    if (!disabled && next !== value) onchange(next);
  }

  function handleKeydown(event: KeyboardEvent, current: number) {
    const step = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1
      : event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const next = (current + step + options.length) % options.length;
    group?.querySelectorAll<HTMLElement>('[role="radio"]')[next]?.focus();
    choose(options[next].value);
  }
</script>

<div
  class="segments"
  class:none={index < 0}
  role="radiogroup"
  aria-label={label}
  style:--count={options.length}
  style:--index={Math.max(0, index)}
  bind:this={group}
>
  <span class="segment-thumb" aria-hidden="true"></span>
  {#each options as option, i (option.value)}
    <button
      type="button"
      class="segment"
      class:on={option.value === value}
      role="radio"
      aria-checked={option.value === value}
      {disabled}
      tabindex={i === Math.max(0, index) ? 0 : -1}
      onclick={() => choose(option.value)}
      onkeydown={(event) => handleKeydown(event, i)}
    >{option.label}</button>
  {/each}
</div>

<style>
  .segments {
    position: relative;
    display: grid;
    grid-template-columns: repeat(var(--count), minmax(0, 1fr));
    flex-shrink: 0;
    padding: 2px;
    border: 1px solid var(--line);
    border-radius: 9px;
    background: var(--paper-2);
  }
  .segment-thumb {
    position: absolute;
    inset: 2px auto 2px 2px;
    width: calc((100% - 4px) / var(--count));
    border-radius: 7px;
    background: var(--bg-elev);
    box-shadow: 0 1px 2px color-mix(in srgb, var(--ink) 14%, transparent);
    transform: translateX(calc(var(--index) * 100%));
    transition: transform var(--ui-duration-base) var(--ui-ease-out);
  }
  .none .segment-thumb { opacity: 0; }
  .segment {
    position: relative;
    min-height: 26px;
    padding: 0 12px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--ink-soft);
    font: inherit;
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
    transition: color var(--ui-duration-fast) var(--ui-ease-out);
  }
  .segment:hover, .segment.on { color: var(--ink-strong); }
  .segment:disabled { cursor: default; opacity: var(--ui-disabled-opacity); }
  .segment:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  :global(.app[data-compact-nav='true']) .segment { min-height: 40px; }
  @media (prefers-reduced-motion: reduce) { .segment-thumb { transition: none; } }
</style>
