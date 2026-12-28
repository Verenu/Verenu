<script lang="ts">
  /** `value` runs from 0 to 1. Without one, the amount of work is unknown. */
  let { value = null, label }: { value?: number | null; label: string } = $props();

  const share = $derived(value === null ? null : Math.min(1, Math.max(0, value)));
</script>

<div
  class="track"
  role="progressbar"
  aria-label={label}
  aria-valuemin={share === null ? undefined : 0}
  aria-valuemax={share === null ? undefined : 100}
  aria-valuenow={share === null ? undefined : Math.floor(share * 100)}
>
  {#if share === null}
    <span class="sweep"></span>
  {:else}
    <span class="fill" style:transform="scaleX({share})"></span>
  {/if}
</div>

<style>
  .track {
    position: relative;
    height: 4px;
    overflow: hidden;
    border-radius: var(--r-full);
    background: var(--paper-3);
  }
  .fill, .sweep { position: absolute; inset: 0; border-radius: inherit; background: var(--voice); }
  .fill { transform-origin: left; transition: transform var(--ui-duration-base) var(--ui-ease-out); }
  .sweep { right: 65%; animation: sweep 1.5s var(--ui-ease-in-out) infinite; }
  @keyframes sweep {
    from { transform: translateX(-100%); }
    to { transform: translateX(286%); }
  }
  @media (prefers-reduced-motion: reduce) {
    .sweep { right: 0; animation: breathe 2.4s ease-in-out infinite; }
    @keyframes breathe {
      0%, 100% { opacity: 0.25; }
      50% { opacity: 0.6; }
    }
  }
</style>
