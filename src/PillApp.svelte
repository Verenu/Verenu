<script lang="ts">
  import { onMount } from 'svelte';
  import { createListenerScope } from './lib/listenerScope';
  import AgentAccessibilityDump from './lib/components/AgentAccessibilityDump.svelte';
  import { describeAudioStatus } from './lib/pill/audioStatus';
  import { createClickAreaReporter } from './lib/pill/clickArea';
  import { createPillController, isListening, type PillView } from './lib/pill/controller';
  import { createPillEngine, ROWS } from './lib/pill/engine';
  import { icons } from './lib/icons';
  import { BUTTONS, type ButtonName } from './lib/pill/layout';

  /** The working glyphs are named for this many dictations, then they speak for themselves. */
  const EXPLAINED_RUNS = 10;
  const RUNS_KEY = 'verenu:pill-runs';

  let stage: HTMLDivElement;
  let pill: HTMLDivElement;
  let ink: HTMLCanvasElement;
  let inner: HTMLDivElement;
  let words: HTMLDivElement[] = $state([]);
  let lines: HTMLDivElement[] = $state([]);
  const buttons = {} as Record<ButtonName, HTMLButtonElement>;
  const tones = {} as Record<'body' | 'line' | 'ink' | 'voice' | 'danger' | 'warning', HTMLElement>;

  let spoken = $state('');
  let label = $state('Dictation');
  let allShown = $state(false);
  let dumpExtras: Record<string, unknown> = $state({ pillState: 'idle' });

  type VoiceUpdate = { levels: number[]; voice: boolean | null; raw: number };
  type Api = typeof import('@tauri-apps/api/core');
  let api: Promise<Api> | undefined;
  const invoke = async (command: string, args?: Record<string, unknown>) =>
    (await (api ??= import('@tauri-apps/api/core'))).invoke(command, args);

  let runs = readRuns();
  function readRuns() {
    try { return Number(localStorage.getItem(RUNS_KEY)) || 0; } catch { return EXPLAINED_RUNS; }
  }
  function countRun() {
    if (runs >= EXPLAINED_RUNS) return;
    runs++;
    try { localStorage.setItem(RUNS_KEY, String(runs)); } catch {}
  }

  let controller: ReturnType<typeof createPillController>;
  const report = createClickAreaReporter(invoke, () => controller.backendState);
  const act = () => void controller.act();
  const press: Record<ButtonName, () => void> = {
    dismiss: () => controller.dismiss(),
    cancel: () => void controller.cancel(),
    confirm: () => void controller.confirm(),
    retry: act,
    resume: act,
    copy: act,
    more: () => controller.toggleAll(),
    sign: () => {},
  };

  onMount(() => {
    const listeners = createListenerScope();
    let mounted = true;
    let shown: PillView['state'] = 'idle';

    const engine = createPillEngine(
      {
        stage, pill, ink, inner, words, buttons, tones,
        rows: lines.map((row) => ({ row, text: row.children[0] as HTMLElement, time: row.children[1] as HTMLElement })),
      },
      {
        onRest: (rest) => {
          report(rest);
          spoken = rest.text;
        },
        onEdge: (animate) => {
          controller.leftPointer();
          void invoke('move_pill', { animate }).catch(() => {});
        },
        explain: () => runs <= EXPLAINED_RUNS,
      },
    );
    controller = createPillController({
      invoke,
      listen: () => engine.listen(),
      change: (view) => {
        if (view.state === 'transcribing' && isListening(shown)) countRun();
        shown = view.state;
        const audio = isListening(view.state) ? describeAudioStatus(view.audio) : '';
        label = ['Dictation', view.context, audio].filter(Boolean).join('. ');
        allShown = view.all;
        engine.show({ ...view });
        dumpExtras = {
          pillState: view.state, backendState: controller.backendState, edge: view.edge, errorMsg: view.message,
          contextLabel: view.context, contextIsApp: view.app, cleanup: view.cleanup, audioStatus: view.audio, open: view.open,
        };
      },
    });
    engine.show(controller.view);

    const appearance = new MutationObserver(() => engine.readTheme());
    appearance.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'style', 'class'] });
    engine.readTheme();
    void document.fonts?.ready.then(() => { if (mounted) engine.remeasure(); });
    void document.fonts?.load('500 12px "Inter Variable"').then(() => { if (mounted) engine.remeasure(); }).catch(() => {});

    // The native side follows the pointer wherever the window system lets it, and
    // then it is the only judge. Two would disagree at the edge.
    let nativePointer = false;
    const point = (on: boolean) => {
      pill.classList.toggle('near', on);
      controller.point(on);
    };
    // Moves without distance are not the user: a pill that appears under a
    // resting pointer must not open by itself, and WebKitGTK repeats the last
    // position when the pointer leaves.
    const onMove = (event: PointerEvent) => {
      if (!nativePointer && (event.movementX || event.movementY)) point(true);
    };
    const onLeave = () => { if (!nativePointer) point(false); };

    (async () => {
      const { listen: nativeListen } = await import('@tauri-apps/api/event');
      if (!mounted) return;
      const registrations: Promise<void>[] = [];
      const listen = <T,>(event: string, handler: (payload: T) => void) => {
        registrations.push(listeners.track(nativeListen<T>(event, ({ payload }) => handler(payload))));
      };
      listen<unknown>('pill-snapshot', controller.receive);
      listen<VoiceUpdate>('audio-envelope', ({ levels, voice, raw }) => {
        engine.hear(levels, voice ?? undefined);
        controller.audioLevel(raw);
      });
      listen<boolean>('pill-hover', (on) => {
        nativePointer = true;
        point(on);
      });
      listen('pill-pointer-left', onLeave);
      listen('pill-speech-detected', () => controller.speechDetected());
      listen('verenu:cancelled-capture-cleared', () => controller.captureCleared());
      try {
        await Promise.all(registrations);
      } catch {
        listeners.dispose();
        console.error('Failed to install pill event listeners.');
        return;
      }
      if (!mounted) return;
      await invoke('frontend_ready').catch((error) => {
        console.error('Failed to complete pill startup handshake:', error);
      });
    })();

    pill.addEventListener('pointermove', onMove, { passive: true });
    pill.addEventListener('pointerleave', onLeave);
    if (import.meta.env.DEV) Object.assign(window, { __pill: { engine, controller } });

    return () => {
      mounted = false;
      appearance.disconnect();
      pill.removeEventListener('pointermove', onMove);
      pill.removeEventListener('pointerleave', onLeave);
      engine.destroy();
      report.stop();
      controller.destroy();
      listeners.dispose();
    };
  });

  const LABELS: Record<ButtonName, string> = {
    dismiss: 'Dismiss', cancel: 'Cancel', confirm: 'Confirm', retry: 'Retry',
    resume: 'Undo — keep recording', copy: 'Copy to clipboard', more: 'Show every step', sign: '',
  };
  const ICONS = { more: 'chevronUp', retry: 'refresh', resume: 'undo', copy: 'copy' } as const;
  const iconOf = (name: ButtonName) => ICONS[name as keyof typeof ICONS];
</script>

{#snippet icon(name: (typeof ICONS)[keyof typeof ICONS] | 'micOff' | 'warning')}
  <svg class="icon" width="15" height="15" viewBox="0 0 24 24" aria-hidden="true">{@html icons[name]}</svg>
{/snippet}

<div class="stage" data-state="idle" bind:this={stage}>
  <canvas bind:this={ink} aria-hidden="true"></canvas>
  <div class="pill" role="group" aria-label={label} bind:this={pill}>
    <div class="inner" bind:this={inner}>
      {#each { length: 4 } as _, i (i)}
        <div class="word" bind:this={words[i]} aria-hidden="true"></div>
      {/each}
      {#each { length: ROWS } as _, i (i)}
        <div class="row" bind:this={lines[i]}><span class="what"></span><span class="time"></span></div>
      {/each}
      {#each BUTTONS as name (name)}
        <button
          type="button"
          class="control {name}"
          class:main={name === 'confirm' || name === 'retry' || name === 'resume' || name === 'copy'}
          aria-label={LABELS[name]}
          aria-expanded={name === 'more' ? allShown : undefined}
          bind:this={buttons[name]}
          onmousedown={(event) => event.preventDefault()}
          onclick={() => { report.press(); press[name](); }}
        >{#if name !== 'sign'}<span class="face">{#if iconOf(name)}{@render icon(iconOf(name))}{:else}<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"
            >{#if name === 'confirm'}<path d="M4 8.4l2.7 2.7 5.3-6" />{:else}<path d="M4.9 4.9l6.2 6.2M11.1 4.9l-6.2 6.2" />{/if}</svg>{/if}</span>{/if}{#if name === 'sign' || name === 'confirm'}<span
            class="signs" aria-hidden="true"><i class="micoff">{@render icon('micOff')}</i><i class="warning">{@render icon('warning')}</i></span>{/if}</button>
      {/each}
    </div>
  </div>
  <span class="spoken" role="status">{spoken}</span>
</div>
<!-- Theme tokens can be any CSS color, so the browser resolves them for the canvas. -->
<div class="tones" aria-hidden="true">
  <i bind:this={tones.body} style:color="var(--pill-bg)"></i>
  <i bind:this={tones.line} style:color="var(--pill-line)"></i>
  <i bind:this={tones.ink} style:color="var(--pill-bar)"></i>
  <i bind:this={tones.voice} style:color="var(--pill-voice, var(--accent))"></i>
  <i bind:this={tones.danger} style:color="var(--danger)"></i>
  <i bind:this={tones.warning} style:color="var(--warning)"></i>
</div>
<AgentAccessibilityDump windowKind="pill" extras={dumpExtras} />

<style>
  .stage { position: fixed; inset: 0; width: 400px; height: 200px; opacity: 0; will-change: opacity; contain: strict; pointer-events: none; }
  canvas { position: absolute; inset: 0; width: 400px; height: 200px; }
  .pill {
    position: absolute; left: 0; top: 0; overflow: hidden; border-radius: 16px; transform-origin: 0 0;
    contain: strict; will-change: transform; color: var(--pill-fg); cursor: default;
    user-select: none; -webkit-user-select: none;
  }
  .pill:global(.live) { pointer-events: auto; }
  .inner { position: absolute; left: 0; top: 0; width: 0; height: 0; font: 500 var(--fs-small, 12.5px)/16px var(--sans); will-change: transform; }
  .word { position: absolute; left: 0; top: 0; opacity: 0; white-space: pre; overflow: hidden; pointer-events: none; will-change: transform, opacity; }
  /* Another app is recording. Inverted, so it never looks like the name of a context. */
  .word:global(.app) { overflow: visible; background: var(--pill-fg); color: var(--pill-bg); box-shadow: 0 0 0 3px var(--pill-fg), -4px 0 0 3px var(--pill-fg), 4px 0 0 3px var(--pill-fg); border-radius: 2px; }
  .row { position: absolute; left: 0; top: 0; display: flex; height: 18px; font-size: 12px; line-height: 18px; white-space: pre; opacity: 0; pointer-events: none; will-change: transform, opacity; }
  .what { flex: 1; min-width: 0; }
  .time { font-variant-numeric: tabular-nums; color: color-mix(in srgb, var(--pill-fg) 58%, var(--pill-bg)); }
  .row:global([data-tone='muted']) { color: color-mix(in srgb, var(--pill-fg) 66%, var(--pill-bg)); }
  .row:global([data-tone='danger']) .what { color: color-mix(in srgb, var(--danger) 78%, var(--pill-fg)); }
  .row:global([data-tone='warning']) .what { color: color-mix(in srgb, var(--warning) 72%, var(--pill-fg)); }
  .control {
    position: absolute; left: 0; top: 0; min-width: 24px; height: 24px; margin: 0; padding: 0; border: 0;
    background: none; color: inherit; font: inherit; font-weight: 600; opacity: 0; outline: none; cursor: default;
    will-change: transform, opacity;
  }
  .control:disabled { pointer-events: none; }
  /* Icons stay level while the pill rotates to another edge. */
  .face, .signs { rotate: var(--level, 0rad); }
  .face {
    display: flex; align-items: center; justify-content: center; height: 24px; border-radius: 12px;
    transition: background-color var(--ui-duration-fast, 140ms) ease, transform var(--ui-duration-press, 90ms) ease;
  }
  .cancel .face, .dismiss .face { color: var(--pill-muted-strong); }
  /* The one button that moves things on is filled: finish, retry, undo, copy. */
  .main .face { width: 22px; height: 22px; margin: 1px; background: var(--pill-fg); color: var(--pill-bg); }
  .pill:global(.near) .control:hover .face { background: var(--pill-hover); }
  .pill:global(.near) .main:hover .face { background: color-mix(in srgb, var(--pill-fg) 86%, var(--pill-bg)); }
  /* What is wrong with the microphone, in the place of the check until the pointer arrives. */
  .confirm .face { opacity: calc(1 - var(--face, 0)); }
  .signs { position: absolute; inset: 0; display: grid; place-items: center; }
  .confirm .signs { opacity: var(--face, 0); transform: scale(calc(0.7 + 0.3 * var(--face, 0))); }
  .signs i { grid-area: 1 / 1; display: none; }
  .stage:global([data-sign='micoff']) .micoff, .stage:global([data-sign='warning']) .signs .warning { display: block; }
  .signs .micoff { color: var(--danger); }
  .signs .warning { color: var(--warning); }
  .more .icon { transform: rotate(calc(var(--flip, 0) * 180deg)); }
  .icon { stroke-width: 2.2; }
  .main .face .icon { width: 13px; height: 13px; stroke-width: 2.5; }
  .control:active .face { transform: scale(0.93); }
  .control:focus-visible .face { box-shadow: inset 0 0 0 2px var(--accent); }
  .main:focus-visible .face { box-shadow: 0 0 0 1px var(--pill-bg), 0 0 0 2px var(--accent); }
  .stage:global(.reduced) .face { transition: none; transform: none; }
  svg { display: block; fill: none; stroke: currentColor; stroke-width: 1.75; stroke-linecap: round; stroke-linejoin: round; }
  .spoken { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  .tones { display: contents; }
</style>
