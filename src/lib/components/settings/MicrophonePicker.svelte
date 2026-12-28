<script lang="ts">
  import { onMount } from 'svelte';
  import { fly, fade } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import CompactSelect from '../CompactSelect.svelte';
  import Dropdown from '../Dropdown.svelte';
  import { phone } from '../../phone/phone.svelte';
  import { invoke } from '../../tauri';
  import { MOTION_MS, MOTION_PX, animateWidth, motionMs, motionPx } from '../../motion';

  /** The microphone row appears on General and on Microphone & sound, so both render this. */
  let { value, target, onselect }: { value: string; target: string; onselect: (device: string) => void } = $props();

  const DEFAULT_DEVICE = 'Default Device';
  const menuId = $derived(`${target}-menu`);
  let devices = $state<string[]>([]);
  let open = $state(false);

  // Asking again on open means a headset plugged in while Settings is open is listed.
  async function refresh() {
    try {
      devices = (await invoke<string[]>('get_microphones')) ?? [];
    } catch (err) {
      console.error('MicrophonePicker: get_microphones failed:', err);
    }
  }

  function toggle() {
    open = !open;
    if (open) void refresh();
  }

  function pick(device: string) {
    open = false;
    if (device !== value) onselect(device);
  }

  onMount(refresh);
</script>

<div class="setting-row" data-setting-target={target}>
  <div>
    <div class="label">Input device</div>
  </div>
  {#if phone.on}
    <CompactSelect {value} options={[{ value: '', label: DEFAULT_DEVICE }, ...devices.map((device) => ({ value: device, label: device }))]} display={value || DEFAULT_DEVICE} label="Input device" onopen={() => void refresh()} onchange={pick} />
  {:else}
  <Dropdown bind:open closeSelector=".mic-dropdown">
    <div class="ui-dropdown mic-dropdown">
      <button
        type="button"
        class="ui-dropdown-trigger ui-dropdown-trigger--compact mic-btn"
        use:animateWidth={{ text: value || DEFAULT_DEVICE, max: 180 }}
        onclick={toggle}
        aria-haspopup="true"
        aria-expanded={open}
        aria-controls={menuId}
        aria-label="Microphone device"
      >
        <span class="mic-btn-label">{value || DEFAULT_DEVICE}</span>
        <svg class:open width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
      </button>
      {#if open}
        <div
          id={menuId}
          class="ui-dropdown-menu ui-dropdown-menu--padded mic-menu scroll-styled scroll-thumb-elev"
          role="group"
          aria-label="Microphone device options"
          in:fly={{ y: -motionPx(MOTION_PX.nudge), duration: motionMs(MOTION_MS.panel), easing: expoOut }}
          out:fade={{ duration: motionMs(MOTION_MS.fast) }}
        >
          <button type="button" class="ui-dropdown-option mic-item" class:active={!value} onclick={() => pick('')}>{DEFAULT_DEVICE}</button>
          {#each devices as device}
            <button type="button" class="ui-dropdown-option mic-item" class:active={value === device} onclick={() => pick(device)}>{device}</button>
          {/each}
          {#if devices.length === 0}<div class="mic-empty">No devices found</div>{/if}
        </div>
      {/if}
    </div>
  </Dropdown>
  {/if}
</div>

<style>
  .mic-btn { max-width: 180px; }
  .mic-btn-label { flex: 1; min-width: 0; overflow: hidden; text-align: left; text-overflow: ellipsis; white-space: nowrap; }
  .mic-menu { width: 240px; }
  .mic-empty { padding: 8px 10px; color: var(--ink-mute); font-size: 12px; text-align: center; }
</style>
