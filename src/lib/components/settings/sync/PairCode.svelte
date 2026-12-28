<script lang="ts">
  import { fly } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { MOTION_MS, MOTION_PX, motionMs, motionPx } from '../../../motion';

  let {
    code,
    id,
    label,
    disabled = false,
    invalid = false,
    describedby,
    input = $bindable(null),
    oncode,
    onsubmit,
  }: {
    code: string;
    id?: string;
    label: string;
    disabled?: boolean;
    invalid?: boolean;
    describedby?: string;
    input?: HTMLInputElement | null;
    /** Makes the cells editable. Without it they only show the code. */
    oncode?: (code: string) => void;
    onsubmit?: () => void;
  } = $props();

  const LENGTH = 6;
  const cells = $derived(Array.from({ length: LENGTH }, (_, index) => code[index] ?? ''));
</script>

<!-- Both devices show the same six cells, so it is clear which number goes where. -->
{#if oncode}
  <div class="code editable" class:invalid class:disabled>
    {#each cells as digit, index (index)}
      <span class="digit" class:current={index === Math.min(code.length, LENGTH - 1)} aria-hidden="true">{digit}</span>
    {/each}
    <input
      {id}
      bind:this={input}
      value={code}
      aria-label={label}
      aria-invalid={invalid}
      aria-describedby={describedby}
      inputmode="numeric"
      autocomplete="off"
      maxlength={LENGTH + 2}
      spellcheck="false"
      {disabled}
      oninput={(event) => {
        const digits = event.currentTarget.value.replace(/\D/g, '').slice(0, LENGTH);
        event.currentTarget.value = digits;
        oncode(digits);
      }}
      onkeydown={(event) => { if (event.key === 'Enter' && code.length === LENGTH) onsubmit?.(); }}
    />
  </div>
{:else}
  <div class="code" role="img" aria-label={code ? `${label} ${code.split('').join(' ')}` : `${label} loading`}>
    {#each cells as digit, index (index)}
      <span class="digit" class:placeholder={!digit}>
        {#if digit}<span in:fly={{ y: motionPx(MOTION_PX.nudge), delay: index * 30, duration: motionMs(MOTION_MS.base), easing: cubicOut }}>{digit}</span>{/if}
      </span>
    {/each}
  </div>
{/if}

<style>
  .code { display: grid; gap: 8px; grid-template-columns: repeat(6, minmax(0, 1fr)); position: relative; }
  .digit { align-items: center; background: var(--paper-2); border: 1px solid var(--line); border-radius: var(--r-sm); color: var(--ink); display: flex; font-size: 26px; font-variant-numeric: tabular-nums; font-weight: 600; height: 56px; justify-content: center; line-height: 1; user-select: text; }
  .digit:nth-child(3) { margin-right: 5px; }
  .digit:nth-child(4) { margin-left: 5px; }
  .digit.placeholder { animation: code-wait 1.4s ease-in-out infinite alternate; }

  .editable .digit { background: var(--card); border-color: var(--line-strong); }
  .editable:focus-within .digit.current { border-color: var(--accent); box-shadow: var(--ui-focus-ring); }
  .invalid .digit { border-color: var(--danger); }
  .disabled { opacity: var(--ui-disabled-opacity); }
  input { appearance: none; background: transparent; border: 0; caret-color: transparent; color: transparent; cursor: text; font-size: 16px; inset: 0; outline: none; padding: 0; position: absolute; width: 100%; }
  input::selection { background: transparent; color: transparent; }

  @keyframes code-wait { from { opacity: 1; } to { opacity: 0.45; } }
  @media (prefers-reduced-motion: reduce) { .digit.placeholder { animation: none; } }
  @media (max-width: 380px) { .code { gap: 5px; } .digit { font-size: 22px; height: 50px; } }
</style>
