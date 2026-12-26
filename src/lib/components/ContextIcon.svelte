<script lang="ts">
  import { icons } from '../icons';
  import Icon from './Icon.svelte';
  import { parseContextIcon } from '../contextIcon';

  let { icon = null, size = 14 }: { icon?: string | null; size?: number } = $props();
  const custom = $derived(parseContextIcon(icon));
  const pair = $derived(custom ? Array.from(new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(custom.text)).length > 1 : false);
  const name = $derived(icon && icon in icons ? (icon as keyof typeof icons) : 'layers');
</script>

{#if custom?.kind === 'emoji'}
  <span class="custom-context-icon emoji" style:width="{size + 6}px" style:height="{size + 6}px" style:font-size="{pair ? size * 0.62 : size}px" aria-hidden="true">{custom.text}</span>
{:else if custom}
  <span class="custom-context-icon letters" style:width="{size + 6}px" style:height="{size + 6}px" style:font-size="{size * (pair && /\p{Extended_Pictographic}/u.test(custom.text) ? 0.56 : 0.7)}px" style:--badge-bg={custom.background} style:--badge-fg={custom.foreground} aria-hidden="true">{custom.text}</span>
{:else}
  <Icon {name} {size} />
{/if}

<style>
  .custom-context-icon { display: inline-flex; align-items: center; justify-content: center; flex-shrink: 0; border-radius: 4px; font-weight: 600; line-height: 1; white-space: nowrap; letter-spacing: -.03em; }
  .emoji { letter-spacing: 0; overflow: hidden; }
  .letters { background: color-mix(in srgb, var(--badge-bg) 82%, transparent); color: color-mix(in srgb, var(--badge-fg) 94%, transparent); }
</style>
