<script lang="ts">
  import { isMac } from '../../../platform';

  let { port, thisName }: { port: number | undefined; thisName: string } = $props();
</script>

<ul class="tips">
  <li>Open Settings > Sync on both devices. Others can only see a device while that page is on its screen.</li>
  <li>Guest and public networks often stop devices from seeing each other.</li>
  <li>Allow Verenu through the firewall on both devices{port ? `, TCP and UDP port ${port} here` : ''}.</li>
  {#if isMac}<li>On this Mac, allow Verenu in System Settings, Privacy & Security, Local Network.</li>{/if}
  <li>You can also start from the other device. This one is named {thisName || 'This device'} there.</li>
</ul>

<style>
  .tips { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 0; padding: 2px 0 8px 18px; }
  .tips li { padding: 2px 0; overflow-wrap: anywhere; }
  .tips li::marker { color: var(--ink-faint); }
</style>
