<script lang="ts">
  import { onMount } from 'svelte';
  import { classifyIpcError } from './lib/errors';
  import { createListenerScope } from './lib/listenerScope';
  import AgentAccessibilityDump from './lib/components/AgentAccessibilityDump.svelte';
  import { describeAudioStatus } from './lib/pill/audioStatus';
  import { createPillController, isListening, type PillView } from './lib/pill/controller';
  import { createPillEngine, type PillRest } from './lib/pill/engine';
  import { BUTTONS, type ButtonName } from './lib/pill/layout';

  /** The working glyphs are named for this many dictations, then they speak for themselves. */
  const EXPLAINED_RUNS = 10;
  const RUNS_KEY = 'verenu:pill-runs';

  let stage: HTMLDivElement;
  let pill: HTMLDivElement;
  let ink: HTMLCanvasElement;
  let inner: HTMLDivElement;
  let words: HTMLDivElement[] = $state([]);
  const buttons = {} as Record<ButtonName, HTMLButtonElement>;
  const tones = {} as Record<'body' | 'line' | 'ink' | 'voice' | 'danger' | 'warning', HTMLElement>;

  let spoken = $state('');
  let title = $state('');
  let dumpExtras: Record<string, unknown> = $state({ pillState: 'idle' });

  type Api = typeof import('@tauri-apps/api/core');
  let api: Promise<Api> | undefined;
  const invoke = async (command: string, args?: Record<string, unknown>) =>
    (await (api ??= import('@tauri-apps/api/core'))).invoke(command, args);

  function markMore(node: HTMLElement) {
    node.classList.toggle('more', node.scrollTop + node.clientHeight < node.scrollHeight - 2);
  }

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
  const act = () => void controller.act();
  const press: Record<ButtonName, () => void> = {
    dismiss: () => controller.dismiss(),
    cancel: () => void controller.cancel(),
    confirm: () => void controller.confirm(),
    retry: act,
    resume: act,
    copy: act,
    unpaste: act,
  };

  onMount(() => {
    const listeners = createListenerScope();
    let mounted = true;
    let shown: PillView['state'] = 'idle';

    // The native side takes clicks only inside this rectangle. Replies carry the
    // state they belong to, so a late one cannot open the next dictation's pill.
    let inputs = Promise.resolve();
    let newest = 0;
    let sent = '';
    function report(rest: PillRest) {
      const ticket = ++newest;
      const expectedState = controller.backendState;
      const key = JSON.stringify([rest.rect, rest.interactive, expectedState]);
      if (key === sent) return;
      sent = key;
      inputs = inputs.then(async () => {
        if (rest.interactive) await invoke('set_pill_hit_rect', rest.rect);
        if (ticket === newest) await invoke('set_pill_interactive', { interactive: rest.interactive, expectedState });
      }).catch(() => { sent = ''; });
    }

    const engine = createPillEngine(
      { stage, pill, ink, inner, words, buttons, tones },
      {
        onRest: (rest) => {
          report(rest);
          spoken = rest.text;
        },
        explain: () => runs <= EXPLAINED_RUNS,
      },
    );
    controller = createPillController({
      invoke,
      change: (view) => {
        if (view.state === 'transcribing' && isListening(shown)) countRun();
        shown = view.state;
        const audio = isListening(view.state) ? describeAudioStatus(view.audio) : '';
        title = [view.context, audio].filter(Boolean).join('. ');
        engine.show({ ...view, message: view.message && classifyIpcError(view.message).message });
        dumpExtras = {
          pillState: view.state, backendState: controller.backendState, edge: view.edge, errorMsg: view.message,
          contextLabel: view.context, cleanup: view.cleanup, audioStatus: view.audio, canUndo: view.canUndo,
        };
      },
    });
    engine.show(controller.view);

    const appearance = new MutationObserver(() => engine.readTheme());
    appearance.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'style', 'class'] });
    engine.readTheme();
    void document.fonts?.ready.then(() => { if (mounted) engine.remeasure(); });
    void document.fonts?.load('500 12px "Inter Variable"').then(() => { if (mounted) engine.remeasure(); }).catch(() => {});

    // Moves without distance are not the user: a pill that appears under a
    // resting pointer must not open by itself, and WebKitGTK repeats the last
    // position when the pointer leaves.
    const onMove = (event: PointerEvent) => {
      if (!event.movementX && !event.movementY) return;
      pill.classList.add('near');
      engine.point(true);
      controller.hold(true);
    };
    const onLeave = () => {
      pill.classList.remove('near');
      engine.point(false);
      controller.hold(false);
    };

    (async () => {
      const { listen: nativeListen } = await import('@tauri-apps/api/event');
      if (!mounted) return;
      const registrations: Promise<void>[] = [];
      const listen = <T,>(event: string, handler: (payload: T) => void) => {
        registrations.push(listeners.track(nativeListen<T>(event, ({ payload }) => handler(payload))));
      };
      listen<unknown>('pill-snapshot', controller.receive);
      listen<number[]>('audio-envelope', (samples) => { if (samples?.length) engine.envelope(samples); });
      listen<number>('audio-level-raw', (level) => controller.audioLevel(level ?? 0));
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
      controller.destroy();
      listeners.dispose();
    };
  });

  const LABELS: Record<ButtonName, string> = {
    dismiss: 'Dismiss', cancel: 'Cancel', confirm: 'Confirm', retry: 'Retry',
    resume: 'Undo — keep recording', copy: 'Copy to clipboard', unpaste: 'Undo paste',
  };
  const TEXT: Partial<Record<ButtonName, string>> = { retry: 'Retry', resume: 'Undo', copy: 'Copy', unpaste: 'Undo' };
</script>

<div class="stage" data-state="idle" bind:this={stage}>
  <canvas bind:this={ink} aria-hidden="true"></canvas>
  <div class="pill" role="group" aria-label="Dictation" {title} bind:this={pill}>
    <div class="inner" bind:this={inner}>
      {#each { length: 4 } as _, i (i)}
        <div class="word" bind:this={words[i]} aria-hidden="true" onscroll={() => markMore(words[i])}></div>
      {/each}
      {#each BUTTONS as name (name)}
        <button
          type="button"
          class="control {name}"
          class:text={TEXT[name]}
          aria-label={LABELS[name]}
          bind:this={buttons[name]}
          onmousedown={(event) => event.preventDefault()}
          onclick={press[name]}
        ><span class="face">{#if TEXT[name]}{TEXT[name]}{:else}<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"
            >{#if name === 'confirm'}<path d="M4 8.4l2.7 2.7 5.3-6" />{:else}<path d="M4.9 4.9l6.2 6.2M11.1 4.9l-6.2 6.2" />{/if}</svg>{/if}</span></button>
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
  <i bind:this={tones.voice} style:color="var(--voice)"></i>
  <i bind:this={tones.danger} style:color="var(--danger)"></i>
  <i bind:this={tones.warning} style:color="var(--warning)"></i>
</div>
<AgentAccessibilityDump windowKind="pill" extras={dumpExtras} />

<style>
  .stage { position: fixed; inset: 0; width: 400px; height: 200px; opacity: 0; will-change: opacity; contain: strict; pointer-events: none; }
  canvas { position: absolute; inset: 0; width: 400px; height: 200px; }
  .pill {
    position: absolute; left: 0; top: 0; overflow: hidden; border-radius: 16px;
    contain: strict; will-change: transform; color: var(--pill-fg); cursor: default;
    user-select: none; -webkit-user-select: none;
  }
  .pill:global(.live) { pointer-events: auto; }
  .inner { position: absolute; left: 0; top: 0; width: 0; height: 0; font: 500 var(--fs-small, 12.5px)/16px var(--sans); will-change: transform; }
  .word { position: absolute; left: 0; top: 0; opacity: 0; white-space: pre; overflow: hidden; pointer-events: none; will-change: transform, opacity; }
  .word:global(.scroll) { overflow-y: auto; overscroll-behavior: contain; scrollbar-width: none; pointer-events: auto; }
  /* The last line fades while there is more below it. */
  .word:global(.scroll.more) { -webkit-mask-image: linear-gradient(#000 calc(100% - 20px), transparent); mask-image: linear-gradient(#000 calc(100% - 20px), transparent); }
  .control {
    position: absolute; left: 0; top: 0; min-width: 24px; height: 24px; margin: 0; padding: 0; border: 0;
    background: none; color: inherit; font: inherit; font-weight: 600; opacity: 0; outline: none; cursor: default;
    will-change: transform, opacity;
  }
  .control:disabled { pointer-events: none; }
  .face {
    display: flex; align-items: center; justify-content: center; height: 24px; border-radius: 12px;
    transition: background-color var(--ui-duration-fast, 140ms) ease, transform var(--ui-duration-press, 90ms) ease;
  }
  .text .face { background: color-mix(in srgb, var(--pill-fg) 11%, transparent); }
  .cancel .face, .dismiss .face { color: var(--pill-muted-strong); }
  .confirm .face { width: 22px; height: 22px; margin: 1px; background: var(--pill-fg); color: var(--pill-bg); }
  .pill:global(.near) .control:hover .face { background: var(--pill-hover); }
  .pill:global(.near) .text:hover .face { background: color-mix(in srgb, var(--pill-fg) 18%, transparent); }
  .pill:global(.near) .confirm:hover .face { background: color-mix(in srgb, var(--pill-fg) 86%, var(--pill-bg)); }
  .control:active .face { transform: scale(0.93); }
  .control:focus-visible .face { box-shadow: inset 0 0 0 2px var(--accent); }
  .confirm:focus-visible .face { box-shadow: 0 0 0 1px var(--pill-bg), 0 0 0 2px var(--accent); }
  .stage:global(.reduced) .face { transition: none; transform: none; }
  svg { display: block; fill: none; stroke: currentColor; stroke-width: 1.75; stroke-linecap: round; stroke-linejoin: round; }
  .spoken { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  .tones { display: contents; }
</style>
