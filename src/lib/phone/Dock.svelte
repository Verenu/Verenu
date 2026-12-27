<script lang="ts">
  import Icon from '../components/Icon.svelte';
  import { appStore } from '../stores';
  import { preloadPage } from '../navigation.svelte';
  import { tapWhileGliding } from './glide';
  import { currentSlot, currentTab, goTab, phone, phoneTabs } from './phone.svelte';
  import { makeRoom, rollIn, rollOut, swap } from './roll';

  let { setup = false, onleave }: {
    /** Settings opened from setup: there is nothing to switch to yet. */
    setup?: boolean;
    onleave: () => void;
  } = $props();

  const tabs = $derived(phoneTabs(appStore.legacyFeaturesEnabled));
  const current = $derived(currentTab());
  const index = $derived(tabs.findIndex((tab) => tab.id === current));
  const slot = $derived(currentSlot());
  const pushed = $derived(Boolean(slot?.open && !slot.split));
  const tools = $derived(Boolean(slot && (slot.rootTools || slot.pageTools || pushed)));
  /** A list and its pages can share one control. It then stays put and only makes room for Back. */
  const control = $derived(pushed ? slot?.pageTools : slot?.rootTools);
  const beside = $derived(slot?.split && slot.pageTools !== slot.rootTools ? slot.pageTools : undefined);

  /** A tab to the right rolls up, a tab to the left rolls down. */
  let last = 0;
  const direction = $derived.by((): 1 | -1 => {
    const turn = index >= last ? 1 : -1;
    last = index;
    return turn;
  });
</script>

<div use:tapWhileGliding class="dock mobile-dock" class:slim={phone.slim && !setup} class:away={phone.keyboard}>
  {#if !setup}
    <div class="tools" class:empty={!tools} inert={phone.slim || !tools}>
      {#key current}
        <div class="face" in:rollIn={{ direction }} out:rollOut={{ direction }}>
          {#if pushed}
            <div class="back" transition:makeRoom>
              <button type="button" class="dock-btn square dock-back" aria-label="Back" onclick={() => slot?.close()}><Icon name="chevronLeft" size={24} /></button>
            </div>
          {/if}
          <div class="controls">
            {#key control}
              <div class="set" transition:swap>{@render beside?.()}{@render control?.()}</div>
            {/key}
          </div>
        </div>
      {/key}
    </div>
  {/if}
  {#if setup}
    <button type="button" class="dock-btn setup-return" onclick={onleave}><Icon name="chevronLeft" size={20} />Back to setup</button>
  {:else}
    <nav class="mobile-nav" aria-label="Primary" style:--count={tabs.length} style:--index={Math.max(0, index)}>
      {#each tabs as tab, i (tab.id)}
        <button type="button" class="mobile-nav-item" class:active={i === index} aria-current={i === index ? 'page' : undefined}
          onpointerdown={() => preloadPage(tab.id)} onclick={() => goTab(tab.id)}>
          <Icon name={tab.icon} size={24} stroke={1.9} /><span class="sr-only">{tab.label}</span>
        </button>
      {/each}
      <span class="mark" aria-hidden="true"></span>
    </nav>
  {/if}
</div>

<style>
  .dock { position: absolute; z-index: 70; right: 12px; bottom: max(12px, var(--safe-bottom)); left: 12px; max-width: 476px; margin-inline: auto; transition: transform 280ms var(--ui-ease-out), opacity 160ms linear; }
  .dock.away { transform: translate3d(0, 200px, 0); opacity: 0; visibility: hidden; transition: none; }
  .mobile-nav { position: relative; z-index: 1; display: flex; height: 60px; padding: 0 6px; border-radius: 24px; background: var(--dock); box-shadow: var(--dock-shadow); }
  .mobile-nav-item { position: relative; display: grid; flex: 1; place-items: center; min-width: 48px; height: 60px; padding: 0 0 6px; border: 0; background: none; color: var(--ink-mute); transition: color 180ms; }
  .mobile-nav-item.active { color: var(--ink); }
  .mobile-nav-item :global(svg) { transition: transform 160ms var(--ui-ease-out); }
  .mobile-nav-item:active :global(svg) { transform: scale(0.82); }
  .mobile-nav-item:focus-visible { outline: 2px solid var(--focus); outline-offset: -4px; border-radius: 20px; }
  .mark { position: absolute; bottom: 9px; left: 6px; width: calc((100% - 12px) / var(--count)); height: 3px; transform: translate3d(calc(var(--index) * 100%), 0, 0); transition: transform 340ms cubic-bezier(0.3, 1.25, 0.5, 1); pointer-events: none; }
  .mark::after { content: ''; position: absolute; left: 50%; width: 18px; height: 3px; margin-left: -9px; border-radius: 3px; background: var(--ink); }

  .tools { position: absolute; right: 0; bottom: 36px; left: 0; height: 88px; border-radius: 24px 24px 0 0; overflow: clip; background: var(--dock); box-shadow: var(--dock-shadow-up); transition: transform 300ms var(--ui-ease-out), opacity 200ms linear; }
  .face { position: absolute; top: 8px; right: 8px; left: 8px; display: flex; height: 48px; contain: layout; }
  /* Its button keeps to the right edge, so it slides in from the left while this grows. */
  .back { display: flex; flex: none; justify-content: flex-end; width: 48px; margin-right: 6px; }
  .controls { display: grid; flex: 1; min-width: 0; }
  .set { display: flex; grid-area: 1 / 1; gap: 6px; min-width: 0; }
  .slim .tools, .tools.empty { transform: translate3d(0, 36px, 0); opacity: 0; }

  .setup-return { width: 100%; justify-content: center; background: var(--dock); box-shadow: var(--dock-shadow); }
  @media (prefers-reduced-motion: reduce) { .dock, .tools, .mark { transition-duration: 1ms; } }
</style>
