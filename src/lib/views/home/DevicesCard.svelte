<script lang="ts">
  import Icon from '../../components/Icon.svelte';
  import DevicePicture from '../../devices/DevicePicture.svelte';
  import { unfold } from '../../motion';
  import { phone } from '../../phone/phone.svelte';
  import { isAndroid } from '../../platform';

  /** Offers a second device to someone who dictates on one. On a phone it folds away by itself; on a computer `HomeHero` does it. */
  let { onadd, ondismiss }: { onadd: () => void; ondismiss: () => void } = $props();
  const away = (node: HTMLElement) => (phone.on ? unfold(node) : { duration: 0 });
</script>

<section class="devices-card" class:plain={phone.on} aria-labelledby="devices-card-title" out:away>
  <DevicePicture scene="card" size={phone.on ? 74 : 54} narrow />
  <div class="words">
    <h2 id="devices-card-title">Use Verenu on your {isAndroid ? 'computer' : 'phone'} too</h2>
    <p>Talk on one, the other goes quiet. One history on both.</p>
  </div>
  <button type="button" class={phone.on ? 'ph-btn main' : 'btn-primary btn-compact'} onclick={onadd}>Add a device</button>
  <button type="button" class="icon-btn close" aria-label="Dismiss" onclick={ondismiss}><Icon name="close" size={phone.on ? 20 : 15} /></button>
</section>

<style>
  .devices-card { position: relative; box-sizing: border-box; display: flex; align-items: center; gap: 20px; width: 100%; padding: 14px 52px 14px 20px; border: 1px solid var(--line); border-radius: var(--r-lg); background: var(--card); }
  .words { flex: 1; min-width: 0; }
  h2 { margin: 0; color: var(--ink); font-size: 14.5px; font-weight: 600; letter-spacing: -0.01em; line-height: 1.4; }
  p { margin: 0; color: var(--ink-soft); font-size: 13px; line-height: 1.5; text-wrap: pretty; }
  .devices-card > button { flex: none; }
  .close { position: absolute; top: 8px; right: 8px; }

  .plain { display: grid; justify-items: start; gap: 14px; padding: 18px 16px 16px; border: 0; border-radius: 18px; background: var(--paper-2); }
  .plain h2 { font-size: 17px; }
  .plain p { margin-top: 2px; font-size: 15px; }
  .plain .ph-btn { width: 100%; min-height: 48px; font-size: 15px; }
  .plain .close { top: 6px; right: 6px; width: 44px; height: 44px; }
</style>
