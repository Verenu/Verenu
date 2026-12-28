<script lang="ts">
  import { onMount } from 'svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import Dropdown from '../Dropdown.svelte';
  import Icon from '../Icon.svelte';
  import { phone } from '../../phone/phone.svelte';
  import { invoke } from '../../tauri';
  import { fitMenu } from '../../menuFit';
  import { animateWidth, menuPop } from '../../motion';
  import { currentMicrophone, NO_MICROPHONES, pickableMicrophones, type MicrophoneChoices } from './microphones';

  /** The microphone row appears on General and on Microphone & sound, so both render this. */
  let { value, target, onselect }: { value: string; target: string; onselect: (device: string) => void } = $props();

  const DEFAULT_DEVICE = 'System default';
  const menuId = $derived(`${target}-menu`);
  let choices = $state.raw<MicrophoneChoices>(NO_MICROPHONES);
  let loaded = $state(false);
  let open = $state(false);
  let everything = $state(false);

  const shown = $derived(pickableMicrophones(choices, value, everything));
  const hiddenCount = $derived(choices.devices.length - pickableMicrophones(choices, value, false).length);
  const current = $derived(currentMicrophone(choices, value, loaded));
  const name = $derived(value ? current.name : DEFAULT_DEVICE);

  // Asking again on open means a headset plugged in while Settings is open is listed.
  async function refresh() {
    try {
      choices = (await invoke<MicrophoneChoices | null>('get_microphone_choices')) ?? NO_MICROPHONES;
      loaded = true;
    } catch (err) {
      console.error('MicrophonePicker: get_microphone_choices failed:', err);
    }
  }

  function toggle() {
    open = !open;
    if (!open) return;
    everything = false;
    void refresh();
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
    {#if current.missing}<div class="desc">Not connected. Verenu uses the system default until it is back.</div>
    {:else if !value && choices.default_name}<div class="desc">{choices.default_name}</div>{/if}
  </div>
  {#if phone.on}
    <CompactSelect {value} options={[{ value: '', label: DEFAULT_DEVICE }, ...shown.map((device) => ({ value: device.id, label: device.name }))]} display={name} label="Input device" onopen={() => void refresh()} onchange={pick} />
  {:else}
  <Dropdown bind:open closeSelector=".mic-dropdown">
    <div class="ui-dropdown mic-dropdown">
      <button
        type="button"
        class="ui-dropdown-trigger ui-dropdown-trigger--compact mic-btn"
        use:animateWidth={{ text: name, max: 180 }}
        onclick={toggle}
        aria-haspopup="true"
        aria-expanded={open}
        aria-controls={menuId}
        aria-label="Microphone device"
        title={value && !current.missing ? name : undefined}
      >
        <span class="mic-btn-label">{name}</span>
        <Icon name="chevronDown" size={12} />
      </button>
      {#if open}
        <div
          id={menuId}
          class="ui-dropdown-menu ui-dropdown-menu--padded mic-menu scroll-styled scroll-thumb-elev"
          role="group"
          aria-label="Microphone device options"
          use:fitMenu
          transition:menuPop
        >
          <button type="button" class="ui-dropdown-option mic-item" class:active={!value} aria-pressed={!value} onclick={() => pick('')}>
            <span>{DEFAULT_DEVICE}{#if choices.default_name}<small>{choices.default_name}</small>{/if}</span><Icon name="check" size={14} />
          </button>
          {#each shown as device (device.id)}
            <button type="button" class="ui-dropdown-option mic-item" class:active={value === device.id} aria-pressed={value === device.id} onclick={() => pick(device.id)}>
              <span>{device.name}{#if device.system}<small class="raw">{device.id}</small>{/if}</span><Icon name="check" size={14} />
            </button>
          {/each}
          {#if loaded && !shown.length}<div class="mic-empty">No microphones found</div>{/if}
          {#if hiddenCount > 0}
            <button type="button" class="mic-everything" aria-pressed={everything} onclick={() => { everything = !everything; }}>{everything ? 'Show only microphones' : `Show everything (${hiddenCount} more)`}</button>
          {/if}
        </div>
      {/if}
    </div>
  </Dropdown>
  {/if}
</div>

<style>
  .mic-btn { max-width: 180px; }
  .mic-btn-label { flex: 1; min-width: 0; overflow: hidden; text-align: left; text-overflow: ellipsis; white-space: nowrap; }
  .mic-menu { width: 264px; }
  .mic-menu .mic-item { display: flex; align-items: center; gap: 10px; white-space: normal; }
  .mic-item > span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .mic-item small { display: block; color: var(--ink-mute); font-size: var(--fs-caption); font-weight: 400; line-height: 1.4; }
  .mic-item .raw { font-family: var(--mono); }
  .mic-item > :global(svg) { opacity: 0; }
  .mic-item.active > :global(svg) { opacity: 1; }
  .mic-everything { flex: 0 0 auto; margin: 2px -4px -4px; padding: 9px 14px; border: 0; border-top: 1px solid var(--line-soft); background: transparent; color: var(--ink-mute); font: 500 var(--fs-small)/1.4 var(--sans); text-align: left; }
  .mic-everything:hover { color: var(--ink); }
  .mic-everything:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; border-radius: var(--r-xs); }
  .mic-empty { padding: 8px 10px; color: var(--ink-mute); font-size: 12px; text-align: center; }
</style>
