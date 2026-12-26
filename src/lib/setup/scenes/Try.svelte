<script lang="ts">
  import { isAndroid, isMac, isWindows } from '../../platform';
  import { hotkeyCodes, matchesHotkey } from '../../hotkey.svelte';
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import { fixLabelForKind, settingsSectionForKind } from '../../errors';
  import { openSetupSettings } from '../../settingsNavigation';
  import { appStore } from '../../stores';
  import { sizeLabel } from '../speechPlan';
  import { chordNames } from '../words';
  import Chord from './Chord.svelte';
  import type { DownloadPace } from '../downloadPace.svelte';
  import type { SetupFlow } from '../setupFlow.svelte';
  import type { TryRecorder } from '../tryRecorder.svelte';

  let { flow, recorder, pace, upgrading, noMicrophone, next, onkey, onengine, onnext, onwriting }: {
    flow: SetupFlow;
    recorder: TryRecorder;
    pace: DownloadPace;
    /** The better speech model is still on its way. */
    upgrading: boolean;
    noMicrophone: boolean;
    /** What the button after a success says. */
    next: string;
    onkey: () => void;
    onengine: () => void;
    onnext: () => void;
    onwriting: () => void;
  } = $props();

  const labels = $derived(chordNames());
  const noShortcut = $derived(!isAndroid && desktopShortcut('dictation')?.active === null);
  /** One of the two keys is down, so only the other one is missing. */
  const missingKey = $derived.by(() => {
    if (isAndroid || recorder.held.size === 0 || matchesHotkey(recorder.held)) return '';
    const down = [...recorder.held].map((code) => code.replace(/(Left|Right)$/, ''));
    const codes = hotkeyCodes().filter(Boolean);
    const left = codes.findIndex((code) => !down.includes(code.replace(/(Left|Right)$/, '')));
    return left < 0 ? '' : labels[left];
  });

  type View = 'checking' | 'blocked' | 'failed-download' | 'waiting' | 'save-failed' | 'listening' | 'practicing' | 'working' | 'failed' | 'done' | 'ready';
  const view = $derived.by((): View => {
    if (recorder.phase === 'listening') return recorder.practicing ? 'practicing' : 'listening';
    if (recorder.phase === 'working') return 'working';
    if (recorder.phase === 'failed') return 'failed';
    if (flow.firstWords) return 'done';
    if (flow.save === 'failed') return 'save-failed';
    const kind = flow.readiness.kind;
    if (kind === 'ready') return flow.canDictate ? 'ready' : 'checking';
    if (kind === 'checking') return 'checking';
    if (kind === 'download-failed') return 'failed-download';
    if (kind === 'downloading' || (kind === 'needs-download' && flow.downloading)) return 'waiting';
    return 'blocked';
  });
  const heardNothing = $derived(!!recorder.error && ['no-speech', 'nothing-transcribed', 'too-quiet', 'too-short'].includes(recorder.error.kind));
  const fix = $derived(recorder.error && !heardNothing ? settingsSectionForKind(recorder.error.kind) : null);
  const hold = $derived(isAndroid ? 'Tap the button' : noShortcut ? 'Hold the button below' : `Hold ${labels.join(' and ')}`);
</script>

{#snippet speak()}
  {#if isAndroid}
    <div class="acts">
      <button class="btn-primary main speak" data-primary data-testid="hold-to-talk" disabled={view === 'working' || view === 'checking'} onclick={() => recorder.toggle()}>
        {recorder.phase === 'listening' ? 'Stop' : view === 'waiting' ? 'Practice' : 'Speak'}
      </button>
    </div>
  {/if}
{/snippet}

{#if view === 'done'}
  <h1 tabindex="-1">You said that.<br />Verenu wrote it.</h1>
  <div data-testid="setup-success">
    <p>{#if isAndroid}Next, a button for this above your keyboard.{:else if noShortcut}Next, a shortcut, so it works in every app.{:else}<Chord /> does the same in any app where you can type.{/if}</p>
    <div class="acts">
      <button class="btn-primary main" data-primary disabled={flow.finishing} onclick={onnext}>{next}</button>
      <button class="btn-quiet main" onclick={() => { flow.firstWords = ''; recorder.reset(); }}>Try again</button>
      <button class="btn-quiet main" onclick={onwriting}>Writing style</button>
    </div>
    {#if upgrading && flow.plan}<p class="note">A more accurate speech model ({sizeLabel(flow.plan.main.sizeMb)}) is downloading. It takes over by itself.</p>{/if}
  </div>
{:else if view === 'listening' || view === 'practicing'}
  <h1 tabindex="-1">{view === 'practicing' ? 'Just like that.' : 'Listening.'}</h1>
  <div aria-live="polite">
    <p class="say">{isAndroid ? 'Tap Stop' : 'Let go'} when you've said it.{view === 'practicing' ? ' This one is practice, so nothing is written yet.' : ''}</p>
    {@render speak()}
  </div>
{:else if view === 'working'}
  <h1 tabindex="-1">Writing it down.</h1>
  <div aria-live="polite">
    <p class="say">{recorder.slow ? 'Still working. The first time takes longer.' : ' '}</p>
    {@render speak()}
  </div>
{:else if recorder.tooQuick && (view === 'ready' || view === 'waiting')}
  <h1 tabindex="-1">Hold it a little longer.</h1>
  <div aria-live="polite">
    <p class="say">{isAndroid ? 'Tap once, talk, then tap Stop.' : `Keep ${noShortcut ? 'the button' : labels.length > 1 ? 'both keys' : 'the key'} down the whole time you talk. Then let go.`}</p>
    {@render speak()}
  </div>
{:else if missingKey && (view === 'ready' || view === 'waiting')}
  <h1 tabindex="-1">Good. Now {missingKey} too.</h1>
  <div aria-live="polite"><p>Keep both down while you talk.</p></div>
{:else if view === 'failed'}
  <h1 tabindex="-1">{heardNothing ? "I didn't catch any words." : 'That one did not work.'}</h1>
  <div aria-live="polite" data-testid="setup-try-error">
    <p>{heardNothing ? `${hold}, talk a little louder, and ${isAndroid ? 'tap Stop' : 'let go'} at the end.` : recorder.error?.message}</p>
    <div class="acts">
      {#if isAndroid}<button class="btn-primary main speak" data-primary onclick={() => recorder.toggle()}>Try again</button>
      {:else if !heardNothing}<button class="btn-primary main" data-primary onclick={() => recorder.reset()}>Try again</button>{/if}
      {#if heardNothing}<button class="btn-quiet main" onclick={() => openSetupSettings('general')}>Choose another microphone</button>{/if}
      {#if fix && recorder.error}<button class="btn-quiet main" onclick={() => openSetupSettings(fix)}>{fixLabelForKind(recorder.error.kind)}</button>{/if}
    </div>
  </div>
{:else if noMicrophone}
  <h1 tabindex="-1">Verenu can't find a microphone.</h1>
  <div aria-live="polite"><p>Plug one in, or connect a headset. This screen will notice.</p></div>
{:else if view === 'waiting'}
  <h1 tabindex="-1">{!appStore.isOnline ? "You're offline." : recorder.practiced > 0 ? 'You have got it.' : 'Practice while it downloads.'}</h1>
  <div>
    <p class="say" aria-live="polite">
      {#if !appStore.isOnline}The download carries on by itself when you're back online. You can practice until then.
      {:else if recorder.silent}Nothing reached the microphone that time. Check that it's on and not muted.
      {:else if recorder.practiced > 0}Your words will appear as soon as the download is done.
      {:else if isAndroid}Tap Practice, say anything, and tap Stop.
      {:else}Hold <Chord />, say anything, and let go.{/if}
    </p>
    {@render speak()}
    {#if appStore.isOnline}
      <p class="note progress" role="progressbar" aria-label="Speech model download" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(pace.progress * 100)}>
        {Math.round(pace.progress * 100)}% <span>{pace.label}</span>
      </p>
    {/if}
    <p class="note"><button class="ui-link" onclick={onkey}>Use an API key instead</button></p>
  </div>
{:else if view === 'failed-download'}
  <h1 tabindex="-1">{appStore.isOnline ? 'The download stopped.' : "You're offline."}</h1>
  <div role="alert" data-testid="setup-download-failed">
    <p>{appStore.isOnline ? flow.failedDownload?.message : "The download carries on by itself when you're back online."}</p>
    <div class="acts">
      <button class="btn-primary main" data-primary onclick={() => flow.retryDownload()}>Try again</button>
      <button class="btn-quiet main" onclick={onkey}>Use an API key instead</button>
    </div>
  </div>
{:else if view === 'save-failed'}
  <h1 tabindex="-1">Your choices were not saved.</h1>
  <div role="alert">
    <p>{flow.saveError}</p>
    <div class="acts"><button class="btn-primary main" data-primary onclick={() => (flow.conflict ? location.reload() : flow.saveChoices())}>{flow.conflict ? 'Reload setup' : 'Try again'}</button></div>
  </div>
{:else if view === 'blocked'}
  {@const kind = flow.readiness.kind}
  <h1 tabindex="-1">{kind === 'key-rejected' ? 'That key was refused.' : kind === 'needs-key' ? 'Verenu still needs a key.' : kind === 'unsupported-language' ? "This model doesn't know your language." : 'Verenu needs a speech model.'}</h1>
  <div data-testid="setup-blocked">
    <p>{kind === 'needs-key' || kind === 'key-rejected' ? 'Without one it has no way to turn your voice into words.' : 'Without one that fits, it has no way to turn your voice into words.'}</p>
    <div class="acts">
      {#if kind === 'needs-key' || kind === 'key-rejected'}<button class="btn-primary main" data-primary onclick={onkey}>{kind === 'needs-key' ? 'Add a key' : 'Replace the key'}</button>{/if}
      <button class={kind === 'needs-key' || kind === 'key-rejected' ? 'btn-quiet main' : 'btn-primary main'} onclick={onengine}>{flow.plan === null ? 'Go back' : 'Choose a speech model'}</button>
    </div>
  </div>
{:else if view === 'checking'}
  <h1 tabindex="-1">One moment.</h1>
  <div aria-live="polite"><p class="say">Getting your speech model ready.</p>{@render speak()}</div>
{:else}
  <h1 tabindex="-1">{#if isAndroid}Tap Speak and answer.{:else}Hold <Chord /> and answer.{/if}</h1>
  <div aria-live="polite">
    <p class="say">Say "Ten minutes away, order without me", or anything you like. Then {isAndroid ? 'tap Stop' : 'let go'}.</p>
    {@render speak()}
    {#if isMac && hotkeyCodes()[0] === 'F5'}
      <p class="note">Nothing happening? F5 may be opening macOS Dictation. Turn it off in System Settings, Keyboard, Dictation, or hold Fn with F5.</p>
    {:else if isWindows && labels.includes('Windows')}
      <p class="note">The Windows key has the Windows logo, next to Ctrl.</p>
    {:else if !isAndroid && labels.includes('Super')}
      <p class="note">Super is the key next to Ctrl, often with a Windows logo.</p>
    {/if}
  </div>
{/if}

<style>
  .speak { min-width: 140px; }
  /* Two lines of room in every state, so the button stays under the thumb. */
  :global(.app[data-android='true']) .say { min-height: 3.2em; }
  .progress { color: var(--ink); font-weight: 500; font-variant-numeric: tabular-nums; }
  .progress span { margin-left: 8px; color: var(--ink-mute); font-weight: 400; }
</style>
