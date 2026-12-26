<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { invoke } from '../tauri';
  import { appStore } from '../stores';
  import { isAndroid } from '../platform';
  import { startPolling } from '../polling';
  import { pageSwap } from '../motion';
  import { localSttStore } from '../localSttStore.svelte';
  import { sendSetupBlocked, SetupFlow } from '../setup/setupFlow.svelte';
  import { setupBlockDelayMs, setupBlockReason } from '../setup/setupBlock';
  import { desktopShortcut } from '../shortcutStatus.svelte';
  import { SetupPermissions } from '../setup/setupPermissions.svelte';
  import { TryRecorder } from '../setup/tryRecorder.svelte';
  import { DownloadPace } from '../setup/downloadPace.svelte';
  import { nextDownload } from '../setup/speechPlan';
  import type { Scene } from '../setup/setupProgress';
  import { LivingMark } from '../setup/stage/mark';
  import Intro from '../setup/stage/Intro.svelte';
  import Chat from '../setup/stage/Chat.svelte';
  import Keys from '../setup/stage/Keys.svelte';
  import Terms from '../setup/scenes/Terms.svelte';
  import Engine from '../setup/scenes/Engine.svelte';
  import Key from '../setup/scenes/Key.svelte';
  import Permission from '../setup/scenes/Permission.svelte';
  import Try from '../setup/scenes/Try.svelte';
  import Done from '../setup/scenes/Done.svelte';
  import WritingDialog from '../setup/scenes/WritingDialog.svelte';

  type Screen = Scene | 'terms';

  const flow = new SetupFlow();
  const permissions = new SetupPermissions();
  const mark = new LivingMark();
  /** The terms wait right behind the first screen, or come first after a restart. */
  const screen = $derived<Screen>(flow.scene !== 'welcome' && flow.needsTerms ? 'terms' : flow.scene);
  let writing = $state(false);
  let microphones = $state<number | null>(null);
  const noMicrophone = $derived(microphones === 0);

  const listening = () => screen === 'try' && !writing && !appStore.settingsOpen;
  const recorder = new TryRecorder(
    () => listening() && flow.canDictate,
    (text) => { flow.firstWords = text; },
    () => listening() && !flow.engineReady && flow.downloading,
  );

  const upgrading = $derived(flow.engine === 'device' && !!flow.plan?.starter && !!nextDownload(flow.plan, localSttStore.models));
  /** The model whose arrival makes dictation work. Null once it does. */
  const awaited = $derived(flow.engine === 'device' && flow.downloading && !flow.engineReady && flow.plan ? nextDownload(flow.plan, localSttStore.models)?.id ?? null : null);
  const pace = new DownloadPace(() => awaited);

  // The floor: a line the logo stands on. It holds the page together and shows how far along setup is.
  let vw = $state(innerWidth);
  let vh = $state(innerHeight);
  const narrow = $derived(vw < 760);
  const FLOOR: Record<Screen, [wide: number, short: number, narrow: number]> = {
    welcome: [0.6, 0.58, 0.6], terms: [0.27, 0.21, 0.15], engine: [0.52, 0.42, 0.4], key: [0.27, 0.21, 0.14], microphone: [0.54, 0.5, 0.46],
    try: [0.5, 0.47, 0.46], typing: [0.5, 0.42, 0.34], done: [0.5, 0.46, 0.38],
  };
  const REACHED: Record<Screen, number> = { welcome: 0, terms: 0.12, engine: 0.28, key: 0.4, microphone: 0.5, try: 0.62, typing: 0.86, done: 1 };
  const floor = $derived(Math.round(vh * FLOOR[screen][narrow ? 2 : vh < 700 ? 1 : 0]));
  const room = $derived(floor - 72);
  const size = $derived(Math.min(room * 0.8, 230, vw * 0.46));
  const beside = $derived(Math.max(44, Math.min(room - 170, 120)));
  const reached = $derived(screen === 'try' && flow.firstWords ? 0.86 : screen === 'done' && !(flow.engineReady && permissions.granted) ? REACHED.try : REACHED[screen]);
  let barsEl: HTMLElement;
  let floorEl: HTMLElement;
  let wordsWritten = $state(false);

  $effect(() => { mark.setFloor(floor); });
  $effect(() => { mark.level = recorder.level; });
  $effect(() => { if (recorder.tooQuick) for (let i = 0; i < 5; i++) mark.kick(i, -900); }); // a small dip, not an alarm
  $effect(() => { if (recorder.phase === 'working') wordsWritten = false; });
  $effect(() => {
    void [screen, size, beside, recorder.phase, flow.keyCheck.status, vw, vh, wordsWritten, flow.firstWords];
    mark.progress = awaited ? pace.progress : flow.engineReady ? 1 : 0;
    untrack(pose);
  });

  function pose() {
    if (screen === 'welcome') return; // the demo leads there
    if (screen === 'try') {
      if (recorder.phase === 'listening') return mark.set({ kind: 'listen', h: beside });
      if (recorder.phase === 'working') return mark.set({ kind: 'think', h: beside });
      if (flow.firstWords) return wordsWritten ? mark.set({ kind: 'mark', h: beside }) : undefined; // the bars are writing
      return mark.set({ kind: awaited ? 'fill' : 'ready', h: beside });
    }
    if (screen === 'key' && flow.keyCheck.status === 'checking') return mark.set({ kind: 'think', h: Math.min(room * 0.72, 120) });
    if (screen === 'terms' || screen === 'key') return mark.set({ kind: 'mark', h: Math.min(room * 0.72, 120) });
    mark.set({ kind: 'fill', h: size });
  }

  // Each screen takes the focus with it, so the keyboard and a screen reader follow along.
  let shownAt = 0;
  let first = true;
  $effect(() => {
    void screen;
    shownAt = performance.now();
    untrack(() => { recorder.visit(screen === 'try'); recorderReset(); });
    if (first) { first = false; return; }
    void tick().then(() => {
      const section = document.querySelector<HTMLElement>(`[data-screen="${screen}"]`);
      (section?.querySelector<HTMLElement>('[data-first]') ?? section?.querySelector<HTMLElement>('h1'))?.focus({ preventScroll: true });
    });
  });
  function recorderReset() { if (recorder.phase === 'failed' || recorder.phase === 'done') recorder.reset(); }

  /** The second click of a double-click must not answer the screen that just appeared. */
  function guardClick(event: MouseEvent) {
    if (performance.now() - shownAt > 350) return;
    event.preventDefault();
    event.stopPropagation();
  }

  /** Enter does the obvious thing without hunting for the button first. */
  function onkeydown(event: KeyboardEvent) {
    // The shortcut itself must never press a focused button, and people do try it early.
    if (event.code === 'Space' && (event.altKey || event.ctrlKey || event.metaKey)) { event.preventDefault(); return; }
    if (event.key !== 'Enter' || event.repeat || event.defaultPrevented || event.isComposing || writing || appStore.settingsOpen) return;
    const focused = document.activeElement;
    if (focused && focused !== document.body && !focused.matches('h1')) return;
    if (performance.now() - shownAt < 350) return;
    document.querySelector<HTMLButtonElement>(`[data-screen="${screen}"] [data-primary]:not(:disabled)`)?.click();
  }

  const needsMicrophone = $derived(flow.asksPermission && !permissions.microphoneGranted);
  const needsTyping = $derived(flow.asksPermission && !permissions.granted);
  const afterEngine = () => flow.go(needsMicrophone ? 'microphone' : 'try');
  function afterTry() {
    if (needsTyping) flow.go('typing');
    else void flow.finish();
  }
  function useKey() {
    flow.chooseKey(flow.keyProvider);
    flow.go('key');
  }
  function useDevice() {
    flow.chooseDevice();
    afterEngine();
  }
  const back = $derived(({ terms: 'welcome', engine: 'welcome', key: 'engine', microphone: 'engine', try: flow.firstWords ? undefined : 'engine' } as Partial<Record<Screen, Scene>>)[screen]);

  $effect(() => {
    // Permission screens move on by themselves, whether the answer came from a prompt or from settings.
    if (!flow.loaded || !permissions.known) return;
    if (screen === 'microphone' && permissions.microphoneGranted) untrack(() => flow.go('try'));
    if (screen === 'typing' && permissions.granted && !isAndroid) untrack(() => flow.go('done'));
  });

  /** What stops this person right now, reported once it has lasted a moment. Typing is the second half of `permissions`. */
  const stepName = $derived(screen === 'terms' ? null : screen === 'typing' ? 'permissions' : flow.analyticsName[screen]);
  const blockReason = $derived(setupBlockReason({
    step: stepName,
    saveFailed: flow.save === 'failed' || flow.finishFailed,
    keySaveFailed: !!flow.keyError,
    missingPermission: screen === 'microphone' && needsMicrophone ? 'microphone' : screen === 'typing' && needsTyping ? 'accessibility' : null,
    shortcutUnavailable: !isAndroid && desktopShortcut('dictation')?.active === null,
    readiness: flow.readiness,
  }));
  $effect(() => {
    const [step, reason] = [stepName, blockReason];
    if (!step || !reason) return;
    const timer = setTimeout(() => sendSetupBlocked(step, reason), setupBlockDelayMs(step));
    return () => clearTimeout(timer);
  });

  async function countMicrophones() {
    const names = await invoke<unknown[] | null>('get_microphones').catch(() => null);
    microphones = Array.isArray(names) ? names.length : null;
  }
  $effect(() => {
    // Listing devices does not open the microphone. Phones always have one and list none.
    if (isAndroid || (screen !== 'try' && screen !== 'done') || needsMicrophone) return;
    const poll = startPolling(countMicrophones, 2500, { immediate: true });
    return () => poll.stop();
  });

  onMount(() => {
    void flow.load();
    const stopWatching = permissions.watch();
    const detach = mark.attach(barsEl, floorEl);
    const resize = () => { vw = innerWidth; vh = innerHeight; };
    addEventListener('resize', resize);
    return () => { stopWatching(); detach(); removeEventListener('resize', resize); };
  });

  const swapIn = (node: HTMLElement) => pageSwap(node, { duration: 250, delay: 90, distance: 10 }, { direction: 'in' });
  const swapOut = (node: HTMLElement) => pageSwap(node, { duration: 110, distance: 0 }, { direction: 'out' });
</script>

<svelte:window {onkeydown} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<main class="setup" class:narrow class:phone={isAndroid} data-testid="setup" aria-label="Set up Verenu" onclickcapture={guardClick}>
  <div class="drag" data-tauri-drag-region aria-hidden="true"></div>
  {#if flow.loaded}
    <header>
      {#if back}<button class="btn-quiet" onclick={() => flow.go(back, 'jumped')}>Back</button>{/if}
      {#if ['engine', 'key', 'microphone', 'try', 'typing'].includes(screen) && !flow.firstWords}
        <button class="btn-quiet later" onclick={() => flow.go('done', 'skipped')}>Finish later</button>
      {/if}
    </header>
  {/if}

  <div class="stage" style:height="{floor}px">
    {#if flow.loaded && screen === 'welcome'}
      <div class="fill" out:swapOut><Intro {mark} {size} small={Math.min(room * 0.32, 120)} /></div>
    {:else if screen === 'try'}
      <div class="fill chat" style:padding-bottom="{beside * 1.2 + 22}px" in:swapIn out:swapOut>
        <Chat {mark} text={flow.firstWords} onwritten={() => (wordsWritten = true)} />
      </div>
    {/if}
  </div>

  <div class="floor" bind:this={floorEl} aria-hidden="true"><div style:transform="scaleX({flow.loaded ? reached : 0})"></div></div>
  <div class="bars" bind:this={barsEl} aria-hidden="true">
    {#each { length: 5 } as _, i (i)}<div><div class="hollow"></div><div class="ink"><b></b></div></div>{/each}
  </div>

  {#if flow.loaded}
    {#key screen}
      <section class="scroll-styled" class:with-keys={screen === 'try' && !isAndroid} data-screen={screen} style:top="{floor + 2}px" in:swapIn out:swapOut>
        {#if screen === 'welcome'}
          <h1 tabindex="-1">You talk.<br />Verenu types.</h1>
          <div>
            <p>In any app, wherever your cursor is.</p>
            <div class="acts"><button class="btn-primary main" data-primary onclick={() => flow.go('engine')}>Get started</button></div>
            {#if flow.saveError}<p class="note bad" role="alert">{flow.saveError} <button class="ui-link" onclick={() => location.reload()}>Reload setup</button></p>{/if}
          </div>
        {:else if screen === 'terms'}<Terms {flow} />
        {:else if screen === 'engine'}<Engine {flow} onnext={afterEngine} onkey={useKey} />
        {:else if screen === 'key'}<Key {flow} onnext={afterEngine} ondevice={useDevice} />
        {:else if screen === 'microphone'}<Permission {permissions} kind="microphone" />
        {:else if screen === 'try'}
          <Try {flow} {recorder} {pace} {upgrading} {noMicrophone} next={needsTyping ? 'Continue' : 'Open Verenu'}
            onkey={useKey} onengine={() => flow.go('engine', 'jumped')} onnext={afterTry} onwriting={() => (writing = true)} />
          {#if flow.saveError && flow.firstWords}<p class="note bad" role="alert">{flow.saveError}</p>{/if}
        {:else if screen === 'typing'}
          <Permission {permissions} kind="typing" onlater={() => flow.go('done', 'skipped')} />
          {#if isAndroid && permissions.granted}<div></div><div class="acts"><button class="btn-primary main" data-primary onclick={() => flow.go('done')}>Continue</button></div>{/if}
        {:else}<Done {flow} {permissions} {pace} {noMicrophone} onwriting={() => (writing = true)} />
        {/if}
      </section>
    {/key}
  {/if}

  {#if screen === 'try' && !isAndroid}
    <div class="keyboard" in:swapIn out:swapOut>
      <Keys held={recorder.held} down={recorder.phase === 'listening'} disabled={recorder.phase === 'working' || !(flow.canDictate || awaited)}
        nudge={recorder.tooQuick ? 1 : 0} onpress={() => recorder.start()} onrelease={() => recorder.stop()} />
    </div>
  {/if}
</main>

{#if writing}<WritingDialog {flow} onclose={() => (writing = false)} />{/if}

<style>
  .setup {
    --side: max(28px, calc((100vw - 1080px) / 2), 6vw);
    --keyboard: clamp(60px, 9.5vh, 84px);
    position: fixed; inset: 0; z-index: 100; overflow: hidden; background: var(--paper); color: var(--ink); font-family: var(--sans);
    user-select: none; -webkit-user-select: none;
  }
  .drag { position: absolute; z-index: 3; inset: 0 0 auto; height: 32px; }
  header { position: absolute; z-index: 3; inset: calc(34px + var(--safe-top)) calc(var(--side) - 10px) auto; display: flex; justify-content: space-between; }
  header .btn-quiet { min-height: 40px; font-size: 14px; }
  .later { margin-left: auto; }

  .stage { position: absolute; inset: 0 0 auto; }
  .fill { position: absolute; inset: 0; }
  .chat { display: flex; flex-direction: column; justify-content: center; padding: 72px var(--side) 0; box-sizing: border-box; }
  .floor { position: absolute; inset: 0 0 auto; height: 1px; background: var(--line-strong); will-change: transform; }
  .floor div { height: 2px; background: var(--ink); transform-origin: 0 0; transition: transform 600ms var(--ui-ease-out); }
  .bars { position: absolute; inset: 0; z-index: 2; pointer-events: none; }
  .bars > div { position: absolute; top: 0; left: 0; width: 40px; height: 900px; border-radius: 20px; overflow: hidden; transform-origin: 0 0; will-change: transform; }
  .bars > div > div { position: absolute; inset: 0; border-radius: 20px; background: var(--ink); will-change: transform; }
  /* The mark rests in ink. The voice color lies over it only while a voice is heard or written. */
  .ink b { position: absolute; inset: 0; border-radius: 20px; background: var(--voice); opacity: 0; transition: opacity 220ms ease; }
  .bars:global(.live) .ink b { opacity: 1; }
  .bars .hollow { opacity: 0.13; }

  section {
    position: absolute; inset: 0; display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.08fr); align-content: start; gap: 20px clamp(32px, 6vw, 88px);
    padding: clamp(24px, 4.6vh, 48px) var(--side) calc(24px + var(--safe-bottom)); overflow-y: auto; box-sizing: border-box;
  }
  section.with-keys { padding-bottom: calc(var(--keyboard) + 44px); }
  .keyboard { position: absolute; z-index: 1; inset: auto var(--side) calc(24px + var(--safe-bottom)); height: var(--keyboard); }

  /* One set of rules for every screen's words and buttons. */
  section :global(h1) { margin: 0; font-size: clamp(30px, 3.7vw, 50px); font-weight: 600; line-height: 1.08; letter-spacing: -0.034em; color: var(--ink); text-wrap: balance; outline: none; }
  section :global(p) { margin: 0; max-width: 46ch; text-wrap: pretty; }
  section > :global(:not(h1)) { padding-top: clamp(2px, 0.6vw, 8px); font-size: 17px; line-height: 1.5; color: var(--ink-soft); }
  section :global(.note) { margin-top: 14px; font-size: 14px; color: var(--ink-mute); }
  section :global(.note.bad) { color: var(--danger); }
  section :global(.ui-link) { font-size: inherit; }
  section :global(.acts) { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-top: 22px; }
  section :global(.main) { min-height: 48px; padding: 10px 22px; font-size: 15px; border-radius: 10px; }
  section :global(.btn-quiet.main) { padding-inline: 14px; }

  @media (max-height: 699px) {
    section { padding-top: 20px; }
    section :global(.acts) { margin-top: 16px; }
    section :global(.main) { min-height: 44px; }
  }

  @media (max-width: 759px) {
    .setup { --side: 24px; }
    header { top: calc(8px + var(--safe-top)); }
    .chat { padding-top: 56px; }
    section { grid-template-columns: minmax(0, 1fr); gap: 12px; padding-top: 22px; }
    section > :global(:not(h1)) { font-size: 16px; }
    section :global(.acts) { margin-top: 18px; }
    section :global(.acts:not(.even) .main) { flex: 1 1 100%; }
  }
</style>
