<script lang="ts" generics="K extends string | number">
  import { tick, untrack, type Snippet } from 'svelte';
  import { reducedMotionEnabled } from '../motion';
  import { currentTab, phone, type PhoneTab } from './phone.svelte';
  import { spring, type Spring } from './spring';

  /** One tab: its first page, and at most one page pushed over it. */
  let { tab, page = null, split = false, onclose = () => {}, onend, root, detail, rootTools, pageTools }: {
    tab: PhoneTab;
    /** The open page, or null for the first one. */
    page?: K | null;
    /** Show both side by side. The caller then always names a page. */
    split?: boolean;
    onclose?: () => void;
    /** The first page was scrolled close to its end. */
    onend?: () => void;
    root: Snippet;
    detail?: Snippet<[K]>;
    rootTools?: Snippet;
    pageTools?: Snippet;
  } = $props();

  const UNDER = -0.26;
  const DIM = 0.55;
  const END_PX = 1500;

  let rootEl = $state<HTMLElement | null>(null);
  let pageEl = $state<HTMLElement | null>(null);
  let dimEl = $state<HTMLElement | null>(null);
  /** The page stays up while it slides away, after its owner has already let go of it. */
  let held = $state.raw<K | null>(untrack(() => page));
  let moving = $state(false);
  let at = untrack(() => (page === null ? 0 : 1));
  let motion: Spring | null = null;
  let opener: HTMLElement | null = null;
  let wasSplit = untrack(() => split);

  function place(p: number) {
    at = p;
    const still = split || p <= 0 || p >= 1;
    if (pageEl) pageEl.style.transform = still ? '' : `translate3d(${(1 - p) * 100}%, 0, 0)`;
    if (rootEl) rootEl.style.transform = still ? '' : `translate3d(${p * UNDER * 100}%, 0, 0)`;
    if (dimEl) dimEl.style.opacity = split ? '0' : String(p * DIM);
  }

  function run(to: 0 | 1, velocity = 0) {
    motion?.stop();
    moving = true;
    motion = spring(at, to, velocity, place, () => {
      motion = null;
      moving = false;
      if (to === 0) held = null;
    }, { k: 380, c: 38 });
  }

  $effect(() => {
    const next = page;
    const side = split;
    untrack(() => {
      // Folding or unfolding the phone changes the layout at once. Nothing should slide then.
      const jump = side || side !== wasSplit;
      wasSplit = side;
      if (jump) {
        motion?.stop();
        motion = null;
        moving = false;
        held = next;
        void tick().then(() => place(next === null ? 0 : 1));
        return;
      }
      if (next !== null) {
        if (held === null) {
          opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
          at = 0;
          moving = true;
          held = next;
          if (tab === currentTab()) phone.slim = false;
          void tick().then(() => {
            if (page === null) return;
            place(0.0001);
            pageEl?.focus({ preventScroll: true });
            run(1);
          });
        } else {
          held = next;
          if (at < 1) run(1);
        }
      } else if (held !== null) {
        if (tab === currentTab()) phone.slim = false;
        run(0);
        if (opener?.isConnected && pageEl?.contains(document.activeElement)) opener.focus({ preventScroll: true });
        opener = null;
      }
    });
  });

  const active = () => (held !== null && pageEl && !split ? pageEl : rootEl);

  function scrollTop(): boolean {
    const target = active();
    if (!target || target.scrollTop < 4) return false;
    target.scrollTo({ top: 0, behavior: reducedMotionEnabled() ? 'auto' : 'smooth' });
    phone.slim = false;
    return true;
  }

  function preview(progress: number | null) {
    if (held === null || split) return;
    if (progress === null) { run(1); return; }
    motion?.stop();
    motion = null;
    moving = true;
    place(Math.min(0.999, 1 - progress * 0.32));
  }

  $effect(() => {
    const slot = { rootTools, pageTools, open: page !== null, split, close: onclose, scrollTop, preview };
    phone.slots[tab] = slot;
  });
  $effect(() => {
    const id = tab;
    return () => { delete phone.slots[id]; };
  });

  // Reading down folds the dock to its icons. Any move back up, or either end, brings its buttons back.
  let lastY = 0;
  function onscroll(event: Event) {
    const node = event.currentTarget as HTMLElement;
    const y = node.scrollTop;
    const moved = y - lastY;
    lastY = y;
    const left = node.scrollHeight - y - node.clientHeight;
    if (node === rootEl && left < END_PX && moved > 0) onend?.();
    if (tab !== currentTab() || moving) return;
    if (y < 30 || moved < -6 || left < 8) { if (phone.slim) phone.slim = false; }
    else if (moved > 3 && y > 60 && !phone.slim) phone.slim = true;
  }
</script>

<div class="stack" class:split class:moving data-page-open={page !== null}>
  <div bind:this={rootEl} class="page root" class:covered={held !== null && !moving && !split} inert={held !== null && !split} role="presentation" tabindex="-1" {onscroll} onpointerdown={() => { lastY = rootEl?.scrollTop ?? 0; }}>
    {@render root()}
  </div>
  {#if held !== null && detail}
    {#if !split}<div bind:this={dimEl} class="dim" aria-hidden="true"></div>{/if}
    {#key held}
      <div bind:this={pageEl} class="page pushed" inert={page === null} role="presentation" tabindex="-1" {onscroll} onpointerdown={() => { lastY = pageEl?.scrollTop ?? 0; }}>
        {@render detail(held)}
      </div>
    {/key}
  {/if}
</div>

<style>
  .stack { position: absolute; inset: 0; overflow: clip; }
  .page { position: absolute; inset: 0; overflow: hidden auto; overscroll-behavior: contain; background: var(--paper); scrollbar-width: none; touch-action: pan-y; outline: none; }
  .page::-webkit-scrollbar { display: none; }
  .covered { visibility: hidden; }
  .moving .page { will-change: transform; }
  .pushed { box-shadow: -1px 0 0 var(--line-soft); }
  .dim { position: absolute; inset: 0; background: #000; opacity: 0; pointer-events: none; }
  .split .root { right: auto; width: min(44%, 360px); }
  .split .pushed { left: min(44%, 360px); }
</style>
