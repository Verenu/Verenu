<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import DeferredView from '../components/DeferredView.svelte';
  import { lazyComponent } from '../lazyComponent.svelte';
  import { pages } from '../navigation.svelte';
  import { appStore } from '../stores';
  import Home from '../views/Home.svelte';
  import Settings from '../views/Settings.svelte';
  import Dock from './Dock.svelte';
  import { currentSlot, currentTab, foldStyleIntoGroups, goTab, phone, phoneTabs, resetPhone, type PhoneTab } from './phone.svelte';
  import PhoneStack from './PhoneStack.svelte';
  import { spring, type Spring } from './spring';

  let { blocked = false }: { /** Setup or a consent screen is on top. */ blocked?: boolean } = $props();

  const groups = lazyComponent(() => import('./PhoneGroups.svelte'));
  const PAGER = { k: 300, c: 33 };
  /** The outer edges belong to the system's back gesture. */
  const EDGE = 26;
  const NO_SWIPE = 'input, textarea, [role="slider"], [role="radiogroup"], [data-no-swipe], .plot';

  const setup = $derived(appStore.setupComplete === false);
  const tabs = $derived(phoneTabs(appStore.legacyFeaturesEnabled));
  const current = $derived(currentTab());
  /** Pages stay mounted once seen, so their place and their scroll position are kept. */
  const mounted = new SvelteSet<PhoneTab>(['home', untrack(currentTab)]);

  let view = $state<HTMLElement | null>(null);
  const pane = (tab: PhoneTab) => view?.querySelector<HTMLElement>(`[data-pane="${tab}"]`) ?? null;

  let shown: PhoneTab = untrack(currentTab);
  let motion: Spring | null = null;
  /** Set when a finger already moved the pages part of the way. */
  let handover: { from: number; velocity: number } | null = null;

  function clear() {
    motion?.stop();
    motion = null;
    for (const node of view?.querySelectorAll<HTMLElement>('.pane') ?? []) {
      node.style.transform = '';
      node.classList.remove('moving');
    }
  }

  function slide(from: HTMLElement, to: HTMLElement, dir: 1 | -1, start: number, velocity: number, end: 0 | 1) {
    from.classList.add('moving');
    to.classList.add('moving');
    motion = spring(start, end, velocity, (p) => {
      from.style.transform = `translate3d(${-dir * p * 100}%, 0, 0)`;
      to.style.transform = `translate3d(${dir * (1 - p) * 100}%, 0, 0)`;
    }, clear, PAGER);
  }

  const place = (tab: PhoneTab) => tabs.findIndex((item) => item.id === tab);

  $effect(() => {
    const next = current;
    untrack(() => {
      mounted.add(next);
      if (next === shown) return;
      const before = pane(shown);
      const after = pane(next);
      const dir = place(next) >= place(shown) ? 1 : -1;
      shown = next;
      phone.slim = false;
      const start = handover;
      handover = null;
      clear();
      if (!before || !after || blocked) return;
      slide(before, after, dir, start?.from ?? 0, start?.velocity ?? 0, 1);
    });
  });

  // ---- Swiping between tabs ----
  type Swipe = { id: number; x: number; y: number; on: boolean; dir: 1 | -1 | 0; q: number; lastX: number; lastAt: number; speed: number };
  let swipe: Swipe | null = null;

  function onpointerdown(event: PointerEvent) {
    if (event.pointerType !== 'touch' || !event.isPrimary || blocked || setup) return;
    const target = event.target as Element;
    if (event.clientX < EDGE || event.clientX > innerWidth - EDGE || currentSlot()?.open || target.closest(NO_SWIPE)) return;
    swipe = { id: event.pointerId, x: event.clientX, y: event.clientY, on: false, dir: 0, q: 0, lastX: event.clientX, lastAt: event.timeStamp, speed: 0 };
  }

  function onpointermove(event: PointerEvent) {
    if (!swipe || event.pointerId !== swipe.id || !view) return;
    const dx = event.clientX - swipe.x;
    const dy = event.clientY - swipe.y;
    if (!swipe.on) {
      if (Math.abs(dy) > 12 && Math.abs(dy) > Math.abs(dx)) { swipe = null; return; }
      if (Math.abs(dx) < 10 || Math.abs(dx) < Math.abs(dy) * 1.3) return;
      swipe.on = true;
      swipe.x += Math.sign(dx) * 10;
      view.setPointerCapture(event.pointerId);
      clear();
    }
    const gap = Math.max(1, event.timeStamp - swipe.lastAt);
    swipe.speed = 0.6 * ((event.clientX - swipe.lastX) / gap) + 0.4 * swipe.speed;
    swipe.lastX = event.clientX;
    swipe.lastAt = event.timeStamp;

    const moved = (event.clientX - swipe.x) / view.clientWidth;
    const dir = moved < 0 ? 1 : -1;
    const next = tabs[place(shown) + dir];
    if (dir !== swipe.dir) for (const node of view.querySelectorAll<HTMLElement>('.pane.moving')) { node.style.transform = ''; node.classList.remove('moving'); }
    swipe.dir = dir;
    swipe.q = Math.min(1, Math.abs(moved)) * (next ? 1 : 0.25);
    const from = pane(shown);
    from?.classList.add('moving');
    if (from) from.style.transform = `translate3d(${-dir * swipe.q * 100}%, 0, 0)`;
    if (!next) return;
    mounted.add(next.id);
    const to = pane(next.id);
    to?.classList.add('moving');
    if (to) to.style.transform = `translate3d(${dir * (1 - swipe.q) * 100}%, 0, 0)`;
  }

  function onpointerup(event: PointerEvent) {
    if (!swipe || event.pointerId !== swipe.id) return;
    const { on, dir, q, speed, lastAt } = swipe;
    swipe = null;
    if (!on || !dir) return;
    const next = tabs[place(shown) + dir];
    const flick = event.timeStamp - lastAt < 90 ? -speed * dir : 0;
    const from = pane(shown);
    const to = next && pane(next.id);
    if (to && event.type === 'pointerup' && (flick > 0.4 || (q > 0.35 && flick > -0.2))) {
      handover = { from: q, velocity: Math.max(0, flick) * 2 };
      goTab(next.id);
    } else if (from) {
      if (to) slide(from, to, dir, q, 0, 0);
      else motion = spring(q, 0, 0, (p) => { from.style.transform = `translate3d(${-dir * p * 100}%, 0, 0)`; }, clear, PAGER);
    }
  }

  $effect(foldStyleIntoGroups);

  onMount(() => {
    // The other tabs are built while nothing else is going on, so the first visit to each one is instant.
    const idle = (work: () => void, wait: number) => setTimeout(() => ('requestIdleCallback' in window ? requestIdleCallback(work, { timeout: 2000 }) : work()), wait);
    const timers = phoneTabs().filter((tab) => tab.id !== 'home').map((tab, i) => idle(() => { if (appStore.setupComplete) mounted.add(tab.id); }, 900 + i * 450));
    return () => { timers.forEach(clearTimeout); clear(); resetPhone(); };
  });
</script>

<svelte:window onkeydown={(event) => {
  if (event.key !== 'Escape' || event.defaultPrevented || (event.target as Element).closest?.('input, textarea') || document.querySelector('[aria-modal="true"]:not([inert]), [role="menu"], .ui-dropdown-menu')) return;
  const slot = currentSlot();
  if (slot?.open && !slot.split) slot.close();
}} />

<div class="phone" class:setup>
  <!-- Swiping is a shortcut. The dock does the same for a keyboard or a screen reader. -->
  <div bind:this={view} class="panes" role="presentation" {onpointerdown} {onpointermove} {onpointerup} onpointercancel={onpointerup}>
    {#each tabs as tab (tab.id)}
      {@const active = tab.id === current}
      <section class="pane" class:active data-pane={tab.id} aria-label={tab.label} inert={!active || blocked && !setup}>
        {#if mounted.has(tab.id) && (!setup || tab.id === 'settings')}
          {#if tab.id === 'home'}<Home />
          {:else if tab.id === 'settings'}<Settings />
          {:else if tab.id === 'insights'}<DeferredView view={pages.insights} />
          {:else if tab.id === 'contexts'}<DeferredView view={groups} />
          {:else}
            <PhoneStack tab={tab.id}>
              {#snippet root()}<div class="older"><DeferredView view={pages[tab.id as 'dictionary' | 'snippets' | 'style']} /></div>{/snippet}
            </PhoneStack>
          {/if}
        {/if}
      </section>
    {/each}
  </div>
  <div class="ground" class:slim={phone.slim && !setup} aria-hidden="true"></div>
  <Dock {setup} onleave={() => { appStore.settingsOpen = false; }} />
</div>

<style>
  .phone { position: relative; flex: 1; min-height: 0; overflow: clip; background: var(--paper); }
  .panes { position: absolute; inset: 0; overflow: clip; touch-action: pan-y; }
  .pane { position: absolute; inset: 0; visibility: hidden; background: var(--paper); }
  .pane.active, .pane:global(.moving) { visibility: visible; }
  .pane:global(.moving) { will-change: transform; }
  /* Text runs out under the dock instead of being cut by it. */
  .ground { position: absolute; right: 0; bottom: 0; left: 0; z-index: 60; height: calc(max(12px, var(--safe-bottom)) + 164px); background: linear-gradient(transparent, var(--paper) 44px); pointer-events: none; transition: transform 300ms var(--ui-ease-out); }
  .ground.slim { transform: translate3d(0, 64px, 0); }
  :global([data-keyboard='open']) .ground { display: none; }
  .older { padding-bottom: var(--phone-end); }
  @media (prefers-reduced-motion: reduce) { .ground { transition-duration: 1ms; } }
</style>
