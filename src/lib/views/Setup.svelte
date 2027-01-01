<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { invoke } from '../tauri';
  import { appStore } from '../stores';
  import { isAndroid, isMac, isWindows } from '../platform';
  import { startPolling } from '../polling';
  import { desktopShortcut } from '../shortcutStatus.svelte';
  import { pageSwap } from '../motion';
  import { localSttStore } from '../localSttStore.svelte';
  import { sendSetupBlocked, SetupFlow } from '../setup/setupFlow.svelte';
  import { setupBlockDelayMs, setupBlockReason } from '../setup/setupBlock';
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
  import Choices from '../setup/scenes/Choices.svelte';
  import Sample from '../setup/stage/Sample.svelte';
  import PairCode from '../components/settings/sync/PairCode.svelte';
  import AddDeviceSteps from '../devices/AddDeviceSteps.svelte';
  import { AddDevice, type AddView } from '../devices/addDevice.svelte';
  import DevicePicture from '../devices/DevicePicture.svelte';
  import { listenForSyncCompletion, syncStore } from '../syncStore.svelte';

  type Screen = Scene | 'terms';

  const flow = new SetupFlow();
  const permissions = new SetupPermissions();
  const mark = new LivingMark();
  /** The terms wait right behind the first screen, or come first after a restart. */
  const screen = $derived<Screen>(flow.scene !== 'welcome' && flow.needsTerms ? 'terms' : flow.scene);
  /** Adding a device has steps of its own, and each is set down like a screen. */
  let add = $state.raw(new AddDevice('start'));
  const place = $derived(screen === 'devices' ? `devices-${add.view}` : screen);
  let microphones = $state<number | null>(null);
  const noMicrophone = $derived(microphones === 0);

  const listening = () => screen === 'try' && !appStore.settingsOpen;
  const recorder = new TryRecorder(
    () => listening() && flow.canDictate,
    (text) => { flow.firstWords = text; },
    () => listening() && !flow.engineReady && flow.downloading,
  );

  const upgrading = $derived(flow.engine === 'device' && !!flow.plan?.starter && !!nextDownload(flow.plan, localSttStore.models));
  /** The model whose arrival makes dictation work. Null once it does. */
  const awaited = $derived(flow.engine === 'device' && flow.downloading && !flow.engineReady && flow.plan ? nextDownload(flow.plan, localSttStore.models)?.id ?? null : null);
  const pace = new DownloadPace(() => awaited);

  // The floor is where the logo stands: the scene is above it, the words are below. Nothing is drawn there.
  let vw = $state(innerWidth);
  let vh = $state(innerHeight);
  const narrow = $derived(vw < 760);
  const FLOOR: Record<Screen, [wide: number, short: number, narrow: number]> = {
    welcome: [0.6, 0.58, 0.6], terms: [0.27, 0.21, 0.15], engine: [0.35, 0.25, 0.22], key: [0.27, 0.21, 0.14], microphone: [0.54, 0.5, 0.46],
    try: [0.5, 0.47, 0.46], choices: [0.31, 0.3, 0.26], typing: [0.5, 0.42, 0.34], done: [0.5, 0.46, 0.38], devices: [0.42, 0.38, 0.32],
  };
  const DEVICE_FLOOR: Partial<Record<AddView, [wide: number, short: number, narrow: number]>> = { start: [0.47, 0.44, 0.4], tailscale: [0.24, 0.21, 0.16], type: [0.4, 0.36, 0.3] };
  const REACHED: Record<Screen, number> = { welcome: 0.05, terms: 0.12, engine: 0.28, key: 0.4, microphone: 0.5, try: 0.62, choices: 0.8, typing: 0.88, devices: 0.94, done: 1 };
  const floorOf = (which: Screen) => Math.round(vh * ((which === 'devices' && DEVICE_FLOOR[add.view]) || FLOOR[which])[narrow ? 2 : vh < 700 ? 1 : 0]);
  const floor = $derived(floorOf(screen));
  const room = $derived(floor - 72);
  const size = $derived(Math.min(room * 0.8, 230, vw * 0.46));
  const introSize = (own: number) => ({ size: Math.min((own - 72) * 0.5, 150, vw * 0.36), small: Math.min((own - 72) * 0.24, 88) });
  const beside = $derived(Math.max(44, Math.min(room - 170, 120)));
  const reached = $derived(screen === 'try' && flow.firstWords ? 0.72 : screen === 'done' && !(flow.engineReady && permissions.granted) ? REACHED.try : REACHED[screen]);
  let barsEl: HTMLElement;
  let wordsWritten = $state(false);

  $effect(() => { mark.setFloor(floor); });
  $effect(() => { mark.level = recorder.level; });
  $effect(() => { if (recorder.tooQuick) for (let i = 0; i < 5; i++) mark.kick(i, -900); }); // a small dip, not an alarm
  $effect(() => { if (recorder.phase === 'working') wordsWritten = false; });
  // The logo is full and dictation works: say so with a ripple, not with more words.
  let wasWaiting = false;
  $effect(() => {
    if (wasWaiting && !awaited && flow.engineReady) mark.wave();
    wasWaiting = !!awaited;
  });
  function written() {
    wordsWritten = true;
    setTimeout(() => { if (wordsWritten) mark.wave(); }, 420); // once the bars are back from writing
  }
  // A choice that does not rewrite the sample still gets a nod.
  let answers = '';
  $effect(() => {
    const now = [flow.usesHeadphones, flow.language, appStore.appearanceMode].join();
    if (answers && answers !== now && screen === 'choices' && untrack(() => wordsWritten)) mark.wave(0.6);
    answers = now;
  });
  // Settings can open over setup. What changed there is the person's choice too.
  let settingsWereOpen = false;
  $effect(() => {
    if (settingsWereOpen && !appStore.settingsOpen) untrack(() => void flow.adoptSettings());
    settingsWereOpen = appStore.settingsOpen;
  });
  $effect(() => {
    void [place, size, beside, recorder.phase, flow.keyCheck.status, add.busy, vw, vh, wordsWritten, flow.firstWords];
    mark.progress = awaited ? pace.progress : flow.engineReady ? 1 : 0;
    untrack(pose);
  });

  function pose() {
    if (screen === 'welcome') return; // the demo leads there
    if (screen === 'devices') {
      if (add.view === 'show' || add.view === 'type') mark.set({ kind: add.view === 'show' || add.busy ? 'think' : 'mark', h: 30 });
      else if (add.view === 'tailscale') mark.set({ kind: 'mark', h: Math.min(room * 0.72, 90) });
      return; // everywhere else the picture leads
    }
    if (screen === 'try') {
      if (recorder.phase === 'listening') return mark.set({ kind: 'listen', h: beside });
      if (recorder.phase === 'working') return mark.set({ kind: 'think', h: beside });
      if (flow.firstWords) return wordsWritten ? mark.set({ kind: 'mark', h: beside }) : undefined; // the bars are writing
      return mark.set({ kind: awaited ? 'fill' : 'ready', h: beside });
    }
    if (screen === 'choices') return wordsWritten ? mark.set({ kind: 'mark', h: Math.min(room * 0.42, 84) }) : undefined; // the bars are writing the sample
    if (screen === 'key' && flow.keyCheck.status === 'checking') return mark.set({ kind: 'think', h: Math.min(room * 0.72, 120) });
    if (screen === 'terms' || screen === 'key') return mark.set({ kind: 'mark', h: Math.min(room * 0.72, 120) });
    mark.set({ kind: 'fill', h: size });
  }

  // Each screen takes the focus with it, so the keyboard and a screen reader follow along.
  let shownAt = 0;
  /** The last screen needs a moment to clear before this one is set down. Later changes on it do not. */
  let arriving = $state(true);
  let first = true;
  $effect(() => {
    void place;
    shownAt = performance.now();
    arriving = true;
    const settled = setTimeout(() => (arriving = false), 1000);
    untrack(() => { recorder.visit(screen === 'try'); recorderReset(); });
    if (first) { first = false; return () => clearTimeout(settled); }
    void tick().then(() => {
      const section = document.querySelector<HTMLElement>(`[data-place="${place}"]`);
      if (place === 'devices-type') return document.getElementById('add-code')?.focus({ preventScroll: true });
      (section?.querySelector<HTMLElement>('[data-first]') ?? section?.querySelector<HTMLElement>('h1'))?.focus({ preventScroll: true });
    });
    return () => clearTimeout(settled);
  });
  function recorderReset() { if (recorder.phase === 'failed' || recorder.phase === 'done') recorder.reset(); }

  /** The second click of a double-click must not answer the screen that just appeared. */
  function guardClick(event: MouseEvent) {
    if (performance.now() - shownAt > (event.detail > 1 ? 600 : 350)) return; // slow double-clicks take up to half a second
    event.preventDefault();
    event.stopPropagation();
  }

  /** Enter does the obvious thing without hunting for the button first. */
  function onkeydown(event: KeyboardEvent) {
    // The shortcut itself must never press a focused button, and people do try it early.
    if (event.code === 'Space' && (event.altKey || event.ctrlKey || event.metaKey)) { event.preventDefault(); return; }
    if (event.key !== 'Enter' || event.repeat || event.defaultPrevented || event.isComposing || appStore.settingsOpen) return;
    const focused = document.activeElement;
    if (focused && focused !== document.body && !focused.matches('h1')) return;
    if (performance.now() - shownAt < 350) return;
    document.querySelector<HTMLButtonElement>(`[data-screen="${screen}"] [data-primary]:not(:disabled)`)?.click();
  }

  const needsMicrophone = $derived(flow.asksPermission && !permissions.microphoneGranted);
  const needsTyping = $derived(flow.asksPermission && !permissions.granted);
  const noShortcut = $derived(!isAndroid && desktopShortcut('dictation')?.active === null);
  const afterEngine = () => flow.go(needsMicrophone ? 'microphone' : 'try');
  const afterTry = () => flow.go('choices');
  /** Skipped where sync does not run, and by someone who has another device already. */
  const offersDevices = $derived(!!syncStore.status?.listener_active && !syncStore.status.peers.length);
  function afterChoices() {
    if (needsTyping) flow.go('typing');
    else if (offersDevices) flow.go('devices');
    else afterDevices();
  }
  /** The last screen says how to start a dictation. It matters to someone who just allowed the typing. */
  let allowedTyping = $state(false);
  function afterTyping(result: 'completed' | 'skipped' = 'completed') {
    allowedTyping = true;
    flow.go(offersDevices ? 'devices' : 'done', result);
  }
  const endsOnDone = $derived(allowedTyping || needsTyping || noShortcut || !flow.engineReady);
  function afterDevices() {
    if (endsOnDone) return flow.go('done');
    if (syncStore.status?.peers.length) void flow.adoptSettings();
    void flow.finish();
  }
  function useKey() {
    flow.chooseKey(flow.keyProvider);
    flow.go('key');
  }
  function useDevice() {
    flow.chooseDevice();
    afterEngine();
  }
  const back = $derived(({ terms: 'welcome', engine: 'welcome', key: 'engine', microphone: 'engine', try: flow.firstWords ? undefined : 'engine', choices: 'try', devices: 'choices' } as Partial<Record<Screen, Scene>>)[screen]);

  $effect(() => {
    if (screen !== 'devices') return;
    const close = untrack(() => { add = new AddDevice('start'); return add.open(); });
    return close;
  });
  // Saved before the two are paired. Saved later, the choices would count as newer than the other device's settings.
  $effect(() => { if (screen === 'devices' && add.peer) untrack(() => { if (flow.engine && !flow.deviceBlocked) flow.saveChoices(); }); });
  // The device it was paired with brings its settings along, now or on the last screen.
  $effect(() => {
    const heard = listenForSyncCompletion(() => void flow.adoptSettings());
    return () => void heard.then((stop) => stop());
  });
  $effect(() => { if (screen === 'devices') return add.watch(); });
  $effect(() => add.clearCode());
  /** Back leaves a side step first, and then the screen. */
  const goBack = () => { if (screen === 'devices' && add.canGoBack) add.look(); else if (back) flow.go(back, 'jumped'); };

  $effect(() => {
    // Permission screens move on by themselves, whether the answer came from a prompt or from settings.
    if (!flow.loaded || !permissions.known) return;
    if (screen === 'microphone' && permissions.microphoneGranted) untrack(() => flow.go('try'));
    if (screen === 'typing' && permissions.granted && !isAndroid) untrack(() => afterTyping());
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
    // Only Windows and macOS list real devices. Phones list none, and Linux lists what the sound server
    // offers, with or without a microphone behind it. There, the recording itself says what is wrong.
    if (!(isWindows || isMac) || (screen !== 'try' && screen !== 'done') || needsMicrophone) return;
    const poll = startPolling(countMicrophones, 2500, { immediate: true });
    return () => poll.stop();
  });

  onMount(() => {
    void flow.load();
    const stopWatching = permissions.watch();
    const detach = mark.attach(barsEl);
    const resize = () => { vw = innerWidth; vh = innerHeight; };
    addEventListener('resize', resize);
    return () => { if (hiddenLogo) hiddenLogo.style.opacity = ''; stopWatching(); detach(); removeEventListener('resize', resize); };
  });

  const swapIn = (node: HTMLElement) => pageSwap(node, { duration: 250, delay: 90, distance: 10 }, { direction: 'in' });
  let hiddenLogo: SVGElement | undefined;
  /** The logo flies to the one in the sidebar. Without a sidebar the page just clears. */
  function leave(node: HTMLElement) {
    const logo = [...document.querySelectorAll<SVGElement>('.rail .brand svg')].find((el) => el.getBoundingClientRect().width > 0);
    node.classList.add('leaving');
    if (!logo || mark.reduced) return { duration: 260, css: (t: number) => `opacity: ${t}` };
    hiddenLogo = logo;
    logo.style.opacity = '0';
    // The name appears once the logo has passed over its place.
    logo.closest('.brand')?.querySelector('.brand-name')?.animate({ opacity: [0, 1] }, { duration: 260, delay: 600, fill: 'backwards' });
    const { width, height } = logo.getBoundingClientRect();
    mark.set({ kind: 'mark', h: Math.min(height, width * 208 / 254), el: logo, whole: true });
    return { duration: 820 };
  }
  const swapOut = (node: HTMLElement) => pageSwap(node, { duration: 110, distance: 0 }, { direction: 'out' });
</script>

<svelte:window {onkeydown} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<main class="setup" class:narrow class:phone={isAndroid} data-testid="setup" aria-label="Set up Verenu" onclickcapture={guardClick} out:leave|global>
  <div class="drag" data-tauri-drag-region aria-hidden="true"></div>
  <div class="progress" role="progressbar" aria-label="Setup progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(reached * 100)}>
    <div style:transform="translateX({((flow.loaded ? reached : 0) - 1) * 100}%)"></div>
  </div>
  {#if flow.loaded}
    <header>
      {#if back && (screen !== 'devices' || !['show', 'type', 'paired'].includes(add.view))}<button class="btn-quiet" data-back onclick={goBack}>Back</button>{/if}
      {#if ['engine', 'key', 'microphone', 'try', 'typing'].includes(screen) && !flow.firstWords && !flow.deviceBlocked}
        <button class="btn-quiet later" onclick={() => flow.go('done', 'skipped')}>Finish later</button>
      {/if}
    </header>
  {/if}

  <!-- Each scene is measured by its own floor, so it holds still while it clears and the floor already moves on. -->
  <div class="stage">
    {#if flow.loaded && screen === 'welcome'}
      {@const own = floorOf('welcome')}
      <div class="fill" style:height="{own}px" out:swapOut><Intro {mark} {...introSize(own)} /></div>
    {:else if screen === 'try'}
      {@const own = floorOf('try')}
      <div class="fill chat" style:height="{own}px" style:padding-bottom="{Math.max(44, Math.min(own - 242, 120)) * 1.2 + 22}px" in:swapIn out:swapOut>
        <Chat {mark} text={flow.firstWords} onwritten={written} />
      </div>
    {:else if screen === 'choices'}
      {@const own = floorOf('choices')}
      <div class="fill chat" style:height="{own}px" style:padding-bottom="{Math.min((own - 72) * 0.42, 84) + 18}px" in:swapIn out:swapOut>
        <Sample {mark} {flow} onwriting={() => (wordsWritten = false)} onwritten={() => (wordsWritten = true)} />
      </div>
    {:else if screen === 'devices'}
      {#key add.view}
        {@const own = floorOf('devices')}
        {@const view = add.view}
        <div class="fill devices" class:coded={view === 'show' || view === 'type'} style:height="{own}px" in:swapIn out:swapOut>
          {#if view === 'show'}<PairCode code={(add.peer?.code ?? '').slice(0, 6)} label="Pairing code" />
          {:else if view === 'type'}<PairCode id="add-code" label="Code shown on {add.peerName}" code={add.code} disabled={add.busy} invalid={!!add.codeError} describedby="add-code-note" oncode={(code) => add.type(code)} onsubmit={() => void add.answer(true)} />
          {:else if view !== 'tailscale'}
            <DevicePicture {mark} {narrow} other={add.other} plus={view === 'get'} size={Math.min(own - (narrow ? 84 : 104), narrow ? 170 : 210)}
              scene={view === 'start' ? 'talk' : view === 'paired' ? 'linked' : view === 'found' ? 'pair' : 'seek'} />
          {/if}
        </div>
      {/key}
    {/if}
  </div>

  <div class="bars" bind:this={barsEl} aria-hidden="true">
    {#each { length: 5 } as _, i (i)}<div><div class="hollow"></div><div class="ink"><b></b></div></div>{/each}
  </div>

  {#if flow.loaded}
    {#key place}
      <section class="scroll-styled" class:arriving class:with-keys={screen === 'try' && !isAndroid} data-screen={screen} data-place={place} style:top="{floor + 2}px" out:swapOut>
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
          <Try {flow} {recorder} {pace} {upgrading} {noMicrophone}
            onkey={useKey} onengine={() => flow.go('engine', 'jumped')} onnext={afterTry} />
          {#if flow.saveError && flow.firstWords}<p class="note bad" role="alert">{flow.saveError}</p>{/if}
        {:else if screen === 'choices'}
          <Choices {flow} next={offersDevices || endsOnDone ? 'Continue' : 'Open Verenu'} onnext={afterChoices} onkey={useKey} />
        {:else if screen === 'typing'}
          <Permission {permissions} kind="typing" onlater={() => afterTyping('skipped')} onnext={() => afterTyping()} />
        {:else if screen === 'devices'}
          <h1 tabindex="-1">{add.heading}</h1>
          <AddDeviceSteps {add} finish={endsOnDone ? 'Continue' : 'Open Verenu'} onfinish={afterDevices} onskip={afterDevices} />
          {#if flow.saveError}<p class="note bad" role="alert">{flow.saveError}</p>{/if}
        {:else}<Done {flow} {permissions} {pace} {noMicrophone} />
        {/if}
      </section>
    {/key}
  {/if}

  {#if screen === 'try' && !isAndroid}
    <div class="keyboard" out:swapOut>
      <Keys held={recorder.held} down={recorder.phase === 'listening'} disabled={recorder.phase === 'working' || !(flow.canDictate || awaited)}
        nudge={recorder.tooQuick ? 1 : 0} onpress={() => recorder.start()} onrelease={() => recorder.stop()} />
    </div>
  {/if}
</main>

<style>
  .setup {
    --side: max(28px, calc((100vw - 1080px) / 2), 6vw);
    --keyboard: clamp(60px, 9.5vh, 84px);
    position: fixed; inset: 0; z-index: 100; overflow: hidden; background: var(--paper); color: var(--ink); font-family: var(--sans);
    user-select: none; -webkit-user-select: none;
  }
  .drag { position: absolute; z-index: 3; inset: 0 0 auto; height: 32px; }
  header { position: absolute; z-index: 3; inset: calc(46px + var(--safe-top)) calc(var(--side) - 10px) auto; display: flex; justify-content: space-between; }
  header .btn-quiet { min-height: 40px; font-size: 14px; }
  header button { animation: setup-appear 320ms ease 120ms backwards; }
  .later { margin-left: auto; }

  .stage { position: absolute; inset: 0 0 auto; }
  .fill { position: absolute; inset: 0 0 auto; }
  .chat { display: flex; flex-direction: column; justify-content: center; padding: 72px var(--side) 0; box-sizing: border-box; }
  .devices { display: flex; align-items: flex-end; justify-content: center; }
  .coded { box-sizing: border-box; padding: 0 var(--side) 62px; }
  .coded :global(.code) { width: min(100%, 540px); }
  .coded :global(.digit) { height: clamp(56px, 13vh, 96px); font-size: clamp(28px, 6.4vh, 50px); border-radius: 14px; }
  .narrow .coded :global(.digit) { height: clamp(52px, 9vh, 68px); font-size: 30px; border-radius: 12px; }
  .progress { position: absolute; z-index: 3; top: calc(24px + var(--safe-top)); left: 25%; width: 50%; height: 6px; overflow: hidden; border-radius: var(--r-full); background: var(--line); pointer-events: none; }
  .progress div { height: 100%; border-radius: inherit; background: var(--ink); transition: transform 700ms var(--ui-ease-out); }
  .bars { position: absolute; inset: 0; z-index: 2; pointer-events: none; }
  .bars > div { position: absolute; top: 0; left: 0; width: 40px; height: 900px; border-radius: 20px; overflow: hidden; transform-origin: 0 0; will-change: transform; }
  .bars > div > div { position: absolute; inset: 0; border-radius: 20px; background: var(--ink); will-change: transform; }
  /* The mark rests in ink. The voice color lies over it only while a voice is heard or written. */
  .ink b { position: absolute; inset: 0; border-radius: 20px; background: var(--voice); opacity: 0; transition: opacity 220ms ease; }
  .bars:global(.live) .ink b { opacity: 1; }
  .bars .hollow { opacity: 0.13; }

  section {
    position: absolute; inset: 0; display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.08fr); grid-template-rows: auto 1fr; align-content: start; gap: 20px clamp(32px, 6vw, 88px);
    padding: clamp(24px, 4.6vh, 48px) var(--side) calc(24px + var(--safe-bottom)); overflow-y: auto; box-sizing: border-box;
  }
  /* Every screen, and every change of state on it, is set down in reading order. */
  section > :global(h1), section > :global(p), section > :global(div > *) { animation: setup-rise 480ms var(--ui-ease-out) backwards; }
  section.arriving { --wait: 100ms; }
  section > :global(h1) { animation-delay: var(--wait, 0ms); }
  section > :global(p) { animation-delay: calc(var(--wait, 0ms) + 40ms); }
  section > :global(div > :nth-child(1)) { animation-delay: calc(var(--wait, 0ms) + 55ms); }
  section > :global(div > :nth-child(2)) { animation-delay: calc(var(--wait, 0ms) + 100ms); }
  section > :global(div > :nth-child(3)) { animation-delay: calc(var(--wait, 0ms) + 145ms); }
  section > :global(div > :nth-child(4)) { animation-delay: calc(var(--wait, 0ms) + 185ms); }
  section > :global(div > :nth-child(5)) { animation-delay: calc(var(--wait, 0ms) + 220ms); }
  section > :global(div > :nth-child(6)) { animation-delay: calc(var(--wait, 0ms) + 250ms); }
  section > :global(div > :nth-child(n + 7)) { animation-delay: calc(var(--wait, 0ms) + 275ms); }
  @keyframes -global-setup-rise { from { opacity: 0; transform: translate3d(0, 16px, 0); } }
  @keyframes -global-setup-appear { from { opacity: 0; } }
  @media (prefers-reduced-motion: reduce) { section > :global(h1), section > :global(p), section > :global(div > *) { animation-name: setup-appear; animation-delay: 0ms; } }
  /* Leaving: the page clears and only the logo travels on, into its place in the app. */
  .setup:global(.leaving) { background: transparent; pointer-events: none; transition: background-color 320ms ease 150ms; }
  .setup:global(.leaving) .ink b { background: var(--accent); opacity: 1; transition: opacity 500ms ease 200ms; }
  .setup:global(.leaving) > :not(.bars) { opacity: 0; transition: opacity 180ms ease; }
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
  /* On its own, its words start where the text above does. */
  .setup:not(.narrow) section :global(.acts > .btn-quiet.main:only-child) { margin-left: -14px; }

  @media (max-height: 699px) {
    section { padding-top: 20px; }
    section :global(.acts) { margin-top: 16px; }
    section :global(.main) { min-height: 44px; }
  }

  @media (max-width: 759px) {
    .setup { --side: 24px; }
    .progress { top: calc(12px + var(--safe-top)); }
    header { top: calc(22px + var(--safe-top)); }
    .chat { padding-top: 56px; }
    section { grid-template-columns: minmax(0, 1fr); grid-template-rows: none; gap: 12px; padding-top: 22px; }
    section > :global(:not(h1)) { font-size: 16px; }
    section :global(.acts) { margin-top: 18px; }
    section :global(.acts:not(.even) .main) { flex: 1 1 100%; }
    section :global(.acts .btn-quiet.main) { flex: 1 1 auto; }
    section.with-keys :global(.acts:not(.even) .main) { flex: 0 1 auto; } /* one row, so the keys below stay clear */
  }
</style>
