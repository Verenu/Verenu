<script lang="ts">
  import { icons } from '../../icons';
  import Callout, { type CalloutSeverity } from '../../components/Callout.svelte';

  let { message, title = '', severity = 'info' }: { message: string; title?: string; severity?: CalloutSeverity } = $props();
  const bell = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${icons.bell}</svg>`;
</script>

<Callout {severity} {title} iconHtml={severity === 'info' ? bell : undefined}>{message}</Callout>
