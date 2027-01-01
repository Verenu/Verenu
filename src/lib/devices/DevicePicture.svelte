<script lang="ts" module>
  export type DeviceKind = 'phone' | 'laptop' | 'monitor';
  /** talk: one listens, two go quiet. pair: two side by side. seek: the other one is not there yet. linked: two that belong together. card: a small still, with a phone that talks. */
  export type PictureScene = 'talk' | 'pair' | 'seek' | 'linked' | 'card';
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import { isAndroid } from '../platform';
  import type { LivingMark } from '../setup/stage/mark';

  /**
   * Your devices, drawn. `size` is the height of a phone and everything else follows from it.
   * With `mark`, the bars of setup move into the device that is this one. Without it they are drawn here.
   */
  let { scene, other = 'phone', size, narrow = false, plus = false, mark }: {
    scene: PictureScene; other?: DeviceKind; size: number; narrow?: boolean;
    /** The other device is missing because it has no Verenu. */
    plus?: boolean;
    mark?: LivingMark;
  } = $props();

  const BARS = [0.34, 0.67, 1, 0.58, 0.3];
  const ROUNDS = 4;
  const TALK_MS = 2900;
  const LANDED_MS = 2900;

  const here: DeviceKind = isAndroid ? 'phone' : 'monitor';
  const devices = $derived<DeviceKind[]>(scene === 'talk' ? ['laptop', 'phone', 'monitor'] : scene === 'card' ? ['monitor', 'phone'] : [here, other]);
  const own = $derived(scene === 'talk' || scene === 'card' ? 1 : 0);
  const unit = $derived(size / 196);
  /** Three in a row on a phone only fit with smaller computers. */
  const desk = $derived(unit * (scene === 'talk' && narrow ? 0.66 : 1));
  const bars = $derived(scene === 'talk' || scene === 'card' ? size * 0.27 : (here === 'phone' ? size * 0.24 : desk * 48));

  const gap = $derived((scene === 'talk' ? (narrow ? 12 : 30) : scene === 'card' ? 22 : narrow ? 26 : 64) * unit);

  let slot = $state<HTMLElement | null>(null);
  /** Someone talks into the phone. In between, what they said has landed on all three. */
  let talking = $state(true);
  let landed = $state(false);

  $effect(() => {
    if (scene !== 'talk') return;
    if (untrack(() => !mark || mark.reduced)) { landed = true; return; }
    let round = 0;
    let timer: ReturnType<typeof setTimeout>;
    const talk = () => {
      talking = true;
      landed = false;
      timer = setTimeout(() => { talking = false; landed = true; timer = setTimeout(() => (++round < ROUNDS ? talk() : rest()), LANDED_MS); }, TALK_MS);
    };
    // Ends on the whole story in one still picture, and costs nothing from then on.
    const rest = () => { talking = true; landed = true; done = true; };
    talk();
    return () => clearTimeout(timer);
  });
  let done = $state(false);

  $effect(() => {
    if (!mark || !slot) return;
    const [bearer, el, h] = [mark, slot, bars];
    const kind = scene !== 'talk' || done || bearer.reduced ? 'mark' : talking ? 'listen' : 'rest';
    const pose = () => bearer.set({ kind, h, el });
    pose();
    // The picture is still sliding into place at first.
    const settled = setTimeout(pose, 420);
    const voice = kind === 'listen' ? setInterval(() => { const t = performance.now() / 1000; bearer.level = 0.45 + 0.3 * Math.sin(t * 9) + 0.25 * Math.sin(t * 23); }, 40) : undefined;
    return () => { clearTimeout(settled); clearInterval(voice); bearer.level = 0; };
  });
  $effect(() => {
    if (scene !== 'linked' || !mark) return;
    const timer = setTimeout(() => mark.wave(), 650);
    return () => clearTimeout(timer);
  });
</script>

<div class="picture {scene}" class:landed={landed || scene === 'linked' || scene === 'card'} style:--u="{unit}px" style:--d="{desk}px" style:--gap="{gap}px" aria-hidden="true">
  {#each devices as kind, i (i)}
    {@const missing = scene === 'seek' && i !== own}
    {#if i > 0 && scene === 'linked'}<div class="link"></div>{/if}
    <div class="device {kind}" class:missing>
      <div class="screen">
        {#if i === own}
          <div class="slot" bind:this={slot} style:height="{bars}px">
            {#if !mark}{#each BARS as height, bar (bar)}<i style:height="{height * 100}%" style:width="{bars * 0.183}px" style:margin-inline="{bars * 0.038}px"></i>{/each}{/if}
          </div>
        {/if}
        {#if missing}{#if plus}<span class="plus"><Icon name="plus" size={Math.max(16, 32 * unit)} /></span>{/if}
        {:else if scene === 'talk'}<div class="lines"><span class="new" style:width="78%"></span><span style:width="92%"></span>{#if i !== own}<span style:width="56%"></span>{/if}</div>
        {:else if i !== own}<div class="lines">{#if scene !== 'pair'}<span class="new" style:width="78%"></span>{/if}<span style:width="92%"></span><span style:width="56%"></span></div>{/if}
        {#if scene === 'talk' && i !== own}<span class="hush" class:on={talking}><Icon name="volumeOff" size={Math.max(12, 17 * unit)} stroke={2} /></span>{/if}
      </div>
      {#if kind !== 'phone'}<div class="stand"></div>{/if}
    </div>
  {/each}
</div>

<style>
  /* Lengths are in drawn pixels: --u for the phone, --d for computers. */
  .picture { display: flex; gap: var(--gap); align-items: flex-end; justify-content: center; }
  .device { position: relative; flex: none; display: flex; flex-direction: column; align-items: center; }
  .screen { position: relative; box-sizing: border-box; display: flex; flex-direction: column; justify-content: center; gap: calc(var(--k) * 11); overflow: hidden; border: max(2px, calc(var(--k) * 3)) solid var(--ink); background: var(--card); }
  .phone { --k: var(--u); }
  .laptop, .monitor { --k: var(--d); }
  .phone .screen { width: calc(var(--k) * 104); height: calc(var(--k) * 196); padding: 0 calc(var(--k) * 14); border-radius: calc(var(--k) * 20); }
  .monitor .screen { width: calc(var(--k) * 216); height: calc(var(--k) * 132); padding: 0 calc(var(--k) * 18); border-radius: calc(var(--k) * 12); }
  .laptop .screen { width: calc(var(--k) * 180); height: calc(var(--k) * 114); padding: 0 calc(var(--k) * 16); border-radius: calc(var(--k) * 12) calc(var(--k) * 12) calc(var(--k) * 4) calc(var(--k) * 4); }
  .stand { background: var(--ink); }
  .monitor .stand { width: calc(var(--k) * 44); height: calc(var(--k) * 16); clip-path: polygon(22% 0, 78% 0, 100% 100%, 0 100%); }
  .laptop .stand { width: calc(var(--k) * 220); height: calc(var(--k) * 9); border-radius: 2px 2px calc(var(--k) * 9) calc(var(--k) * 9); }

  .slot { display: flex; align-items: flex-end; justify-content: center; flex: none; width: 100%; }
  .slot i { flex: none; border-radius: 99px; background: var(--voice); }
  .lines { display: grid; gap: calc(var(--k) * 8); }
  .lines span { height: max(2px, calc(var(--k) * 7)); border-radius: 99px; background: var(--line-strong); }
  .lines .new { background: var(--voice); transform: scaleX(0); transform-origin: 0 50%; opacity: 0; transition: opacity 260ms ease; }
  .landed .new { transform: none; opacity: 1; transition: transform 620ms var(--ui-ease-out), opacity 120ms ease; }
  .landed .device:not(.phone) .new { transition-delay: 160ms; }

  .hush { position: absolute; right: calc(var(--k) * 8); bottom: calc(var(--k) * 8); display: grid; place-items: center; width: max(20px, calc(var(--k) * 30)); height: max(20px, calc(var(--k) * 30)); border-radius: 50%; background: var(--ink); color: var(--paper); opacity: 0; transform: scale(0.6); transition: opacity 180ms ease, transform 260ms var(--ui-ease-out); }
  .hush.on { opacity: 1; transform: none; }

  .missing .screen { align-items: center; border-style: dashed; border-color: var(--ink-faint); background: none; }
  .missing .stand { background: var(--ink-faint); }
  .plus { color: var(--ink-mute); }

  /* Reaches from one to the other without moving them apart. */
  .link { align-self: center; flex: none; width: var(--gap); height: max(2px, calc(var(--u) * 3)); margin-inline: calc(var(--gap) * -1); border-radius: 99px; background: var(--ink); transform-origin: 0 50%; animation: join 520ms var(--ui-ease-out) 260ms backwards; }
  @keyframes join { from { transform: scaleX(0); } }
  @media (prefers-reduced-motion: reduce) {
    .link { animation: none; }
    .lines .new, .hush { transition: none; }
  }
</style>
