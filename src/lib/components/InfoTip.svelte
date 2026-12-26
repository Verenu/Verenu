<script lang="ts">
  import { popoverPop } from '../motion';
  import Icon from './Icon.svelte';

  let { text, label = 'More information' }: { text: string; label?: string } = $props();

  const id = $props.id();
  let open = $state(false);
  let button = $state<HTMLButtonElement | null>(null);
  let position = $state({ left: 0, top: 0, above: false });
  const WIDTH = 264;

  function show() {
    const rect = button?.getBoundingClientRect();
    if (!rect) return;
    const left = Math.max(12, Math.min(rect.left + rect.width / 2 - WIDTH / 2, window.innerWidth - WIDTH - 12));
    const above = rect.bottom + 140 > window.innerHeight;
    position = { left, top: above ? rect.top - 8 : rect.bottom + 8, above };
    open = true;
  }
  const hide = () => { open = false; };
</script>

<svelte:window
  onkeydowncapture={(event) => { if (open && event.key === 'Escape') { event.stopPropagation(); hide(); } }}
  onscrollcapture={() => { if (!open) return; if (document.activeElement === button) show(); else hide(); }}
/>

<button
  bind:this={button}
  type="button"
  class="info-tip"
  aria-label={label}
  aria-describedby={open ? id : undefined}
  onmouseenter={show}
  onmouseleave={hide}
  onfocus={show}
  onblur={hide}
  onclick={(event) => { event.stopPropagation(); if (!open) show(); }}
><Icon name="info" size={14} /></button>
{#if open}
  <span {id} role="tooltip" class="info-tip-bubble" class:above={position.above} style:left="{position.left}px" style:top="{position.top}px" style:width="{WIDTH}px">
    <span class="info-tip-text" transition:popoverPop={{ origin: position.above ? 'bottom center' : 'top center' }}>{text}</span>
  </span>
{/if}

<style>
  .info-tip { display: inline-flex; padding: 3px; margin: -3px; border: 0; border-radius: 50%; background: transparent; color: var(--ink-faint); cursor: help; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  .info-tip:hover, .info-tip:focus-visible { color: var(--ink-strong); }
  .info-tip:focus-visible { outline: 2px solid var(--accent); outline-offset: 0; }
  .info-tip-bubble { position: fixed; z-index: 200; pointer-events: none; }
  .info-tip-bubble.above { transform: translateY(-100%); }
  .info-tip-text { display: block; padding: 9px 12px; border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--bg-elev); box-shadow: var(--shadow-popover); color: var(--ink-soft); font-size: var(--fs-small); font-weight: 400; line-height: 1.45; letter-spacing: 0; text-wrap: pretty; }
</style>
