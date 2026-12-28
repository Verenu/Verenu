<script module lang="ts">
  let enableReuseAfterSetup = false;
  let enableRealtimeAfterSetup = false;
</script>

<script lang="ts">
  import { onDestroy } from 'svelte';
  import Toggle from '../Toggle.svelte';
  import Callout from '../Callout.svelte';
  import Disclosure from '../Disclosure.svelte';
  import MicrophonePicker from './MicrophonePicker.svelte';
  import MicrophoneTest from './MicrophoneTest.svelte';
  import InfoTip from '../InfoTip.svelte';
  import Segmented from '../Segmented.svelte';
  import { otherSoundChoice, otherSoundOptions, otherSoundSettings, type OtherSound } from './otherSound';
  import SettingSlider from './SettingSlider.svelte';
  import SettingsFold from './SettingsFold.svelte';
  import LocalDownloadProgress from './LocalDownloadProgress.svelte';
  import { isAndroid, isLinux, isMac, isWindows } from '../../platform';
  import { booleanSettingHandler, loadSettingsSnapshot, saveSetting, saveSettingIfUnchanged } from '../../settings';
  import { unfold } from '../../motion';
  import { defaultMicGain, micGainAdvice, shouldPersistMicGain } from './audioGain';
  import { invoke, listen } from '../../tauri';
  import { createListenerScope } from '../../listenerScope';

  type ReuseStatus = { state: 'unknown' | 'not_installed' | 'unavailable' | 'checking' | 'installing' | 'removing' | 'ready' | 'error'; message: string; has_files?: boolean; progress?: number | null };
  let reuseStatus = $state<ReuseStatus>({ state: 'unknown', message: 'Checking availability…' });
  let reuseEnabled = $state(false);
  let reuseError = $state(false);
  let realtimeEnabled = $state(false);
  let realtimeReady = $state(false);
  let realtimeError = $state(false);
  let reuseTimer: ReturnType<typeof setTimeout> | null = null;
  let reuseDisposed = false;

  let reuseResolved = $state(false);
  let reuseEligible = $state(false);
  let reuseCleanupOnly = $state(false);
  let reuseConfirmRemove = $state(false);
  let fadesOpen = $state(false);
  let moreOpen = $state(false);
  let reuseRemoveError = $state('');
  let realtimeSetupError = $state(false);

  function reuseErrorMessage(err: unknown, fallback: string): string {
    const detail = typeof err === 'string' ? err : err instanceof Error ? err.message : '';
    return detail.trim() || fallback;
  }

  async function refreshReuseStatus() {
    try { reuseStatus = await invoke<ReuseStatus | null>('nvidia_reuse_status') ?? { state: 'unavailable', message: 'NVIDIA RE-USE is available in the desktop app.' }; }
    catch (err) { reuseStatus = { state: 'error', message: reuseErrorMessage(err, 'Could not check the NVIDIA runtime.') }; }
    try { realtimeReady = await invoke<boolean>('nvidia_reuse_realtime_ready') ?? false; }
    catch { realtimeReady = false; }
    if (enableRealtimeAfterSetup && reuseStatus.state === 'ready' && realtimeReady) {
      enableRealtimeAfterSetup = false;
      realtimeSetupError = false;
      await handleRealtime(true);
    } else if (enableRealtimeAfterSetup && reuseStatus.state === 'ready' && !realtimeReady) {
      enableRealtimeAfterSetup = false;
      realtimeSetupError = true;
    } else if (reuseStatus.state === 'error' || reuseStatus.state === 'unavailable') {
      enableRealtimeAfterSetup = false;
    }
    if (enableReuseAfterSetup && reuseStatus.state === 'ready') {
      enableReuseAfterSetup = false;
      if (!noiseReduction) await handleNoiseReduction(true);
      if (noiseReduction) await handleReuse(true);
    } else if (reuseStatus.state === 'error' || reuseStatus.state === 'unavailable') {
      enableReuseAfterSetup = false;
    }
    if (reuseStatus.state === 'unavailable') {
      reuseEligible = false;
      reuseCleanupOnly = !!reuseStatus.has_files;
    } else if (['not_installed', 'installing', 'ready'].includes(reuseStatus.state)) {
      reuseEligible = true;
      reuseCleanupOnly = false;
    } else if (reuseStatus.state === 'error' && reuseResolved && !reuseCleanupOnly) reuseEligible = true;
    reuseResolved = true;
    if (!reuseDisposed) {
      const delay = ['unknown', 'checking', 'installing', 'removing'].includes(reuseStatus.state) ? 1500 : 10000;
      reuseTimer = setTimeout(() => void refreshReuseStatus(), delay);
    }
  }

  async function installReuse() {
    if (reuseTimer) clearTimeout(reuseTimer);
    try { await invoke('nvidia_reuse_install'); await refreshReuseStatus(); }
    catch (err) {
      enableReuseAfterSetup = false;
      reuseStatus = { state: 'error', message: reuseErrorMessage(err, 'Could not start runtime setup.') };
      if (!reuseDisposed) reuseTimer = setTimeout(() => void refreshReuseStatus(), 10000);
    }
  }

  async function checkReuse() {
    if (reuseTimer) clearTimeout(reuseTimer);
    reuseStatus = { state: 'checking', message: 'Testing the GPU and model…' };
    try { await invoke('nvidia_reuse_check'); await refreshReuseStatus(); }
    catch (err) {
      reuseStatus = { state: 'error', message: reuseErrorMessage(err, 'Could not check the NVIDIA runtime.') };
      if (!reuseDisposed) reuseTimer = setTimeout(() => void refreshReuseStatus(), 10000);
    }
  }

  const reuseBusy = $derived(['checking', 'installing', 'removing'].includes(reuseStatus.state));
  const reuseCanRemove = $derived(!!reuseStatus.has_files && !reuseBusy);
  const reuseDesc = $derived(
    reuseStatus.state === 'ready' ? 'Uses your NVIDIA graphics card for stronger noise removal.'
    : reuseStatus.state === 'installing' ? 'Downloading and setting up the runtime…'
    : reuseStatus.state === 'checking' ? 'Testing the GPU and model…'
    : reuseStatus.state === 'removing' ? 'Deleting runtime files…'
    : reuseStatus.has_files ? 'Setup is incomplete. Turn on to finish, or delete the files.'
    : 'Stronger noise removal on your NVIDIA graphics card. Downloads several GB and needs 20 GiB free.'
  );
  const reuseProgressLabel = $derived(
    reuseStatus.state === 'removing' ? 'Deleting' : reuseStatus.state === 'checking' ? 'Testing' : 'Setting up'
  );

  const handleReuse = booleanSettingHandler('nvidia_reuse_enabled', value => reuseEnabled = value, () => reuseError = true);
  const handleRealtime = booleanSettingHandler('nvidia_reuse_realtime_enabled', value => realtimeEnabled = value, () => realtimeError = true);

  async function changeRealtime(value: boolean) {
    if (!value) realtimeSetupError = false;
    if (value && !realtimeReady) {
      realtimeSetupError = false;
      enableRealtimeAfterSetup = true;
      if (reuseTimer) clearTimeout(reuseTimer);
      try { await invoke('nvidia_reuse_realtime_install'); await refreshReuseStatus(); }
      catch {
        enableRealtimeAfterSetup = false;
        realtimeSetupError = true;
        if (!reuseDisposed) reuseTimer = setTimeout(() => void refreshReuseStatus(), 10000);
      }
      return;
    }
    await handleRealtime(value);
  }

  async function retryRealtime() {
    await changeRealtime(true);
  }

  async function removeReuse() {
    reuseConfirmRemove = false;
    reuseRemoveError = '';
    enableReuseAfterSetup = false;
    enableRealtimeAfterSetup = false;
    if (reuseTimer) clearTimeout(reuseTimer);
    if (realtimeEnabled) await handleRealtime(false);
    if (realtimeEnabled) { reuseRemoveError = 'Could not turn off real-time RE-USE.'; void refreshReuseStatus(); return; }
    if (reuseEnabled) await handleReuse(false);
    if (reuseEnabled) {
      reuseRemoveError = 'Could not turn off NVIDIA RE-USE, so the files were not deleted.';
      void refreshReuseStatus();
      return;
    }
    reuseStatus = { ...reuseStatus, state: 'removing', message: 'Deleting runtime files…' };
    try { await invoke('nvidia_reuse_remove'); }
    catch (err) { reuseRemoveError = reuseErrorMessage(err, 'Could not delete the NVIDIA runtime files.'); }
    await refreshReuseStatus();
  }

  async function changeReuse(value: boolean) {
    reuseRemoveError = '';
    if (!value && realtimeEnabled) {
      await handleRealtime(false);
      if (realtimeEnabled) return;
    }
    if (value && reuseStatus.state !== 'ready') {
      enableReuseAfterSetup = true;
      await installReuse();
      return;
    }
    if (value && !noiseReduction) await handleNoiseReduction(true);
    if (!value || noiseReduction) await handleReuse(value);
  }

  let noiseReduction = $state(true);
  let echoCancellation = $state(false);
  let echoProblem = $state<string | null>(null);
  const listeners = createListenerScope();
  let duckTarget = $state(100);
  let savedDuckTarget = $state(100);
  let lastLowered = 25;
  let duckFadeDown = $state(250);
  let duckFadeUp = $state(150);
  let duckUpSmooth = $state(true);
  let muteAudio = $state(false);
  let exclusiveMic = $state(false);
  let pauseMediaDuringDictation = $state(false);
  let microphone = $state('');
  let soundEffectsVolume = $state(100);
  let micGain = $state(defaultMicGain(isAndroid));
  let micGainSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let lastSavedMicGain: number | null = null;
  let micGainChangedByUser = false;
  let micGainLoaded = $state(false);
  let audioSettingsLoadError = $state(false);
  let audioSettingsRetrying = $state(false);
  let micGainSaving: Promise<void> | null = null;
  let micGainError = $state(false);
  let micMuteButton = $state(false);
  let micMuteButtonError = $state(false);
  const gainAdvice = $derived(micGainAdvice(micGain, noiseReduction));

  // A folded row must not hide something that needs attention.
  $effect(() => {
    if ((echoCancellation && echoProblem) || (reuseEnabled && reuseStatus.state === 'error') || realtimeSetupError) moreOpen = true;
  });

  async function loadSettings() {
    try {
      const { noise_reduction: nr, nvidia_reuse_enabled: reuse, nvidia_reuse_realtime_enabled: realtime, echo_cancellation: echo, mic_mute_button_dictation: muteButton, mute_audio: mute, exclusive_mic: exclusive,
        pause_media_during_dictation: pauseMedia, microphone_device: device,
        play_start_stop_sounds: legacySounds, sound_effects_volume: savedVolume,
        mic_gain: savedGain, duck_audio: duck, duck_target: target,
        duck_fade_down_ms: fadeDown, duck_fade_up_ms: fadeUp,
        duck_fade_up_curve: upCurve } = await loadSettingsSnapshot();
      noiseReduction = nr ?? true;
      reuseEnabled = reuse ?? false;
      realtimeEnabled = realtime ?? false;
      echoCancellation = echo ?? false;
      micMuteButton = muteButton ?? false;
      duckTarget = isLinux && !isAndroid && mute ? 0 : duck ? target ?? 25 : 100;
      savedDuckTarget = duckTarget;
      if (duckTarget > 0 && duckTarget < 100) lastLowered = duckTarget;
      duckFadeDown = fadeDown ?? 250;
      duckFadeUp = fadeUp ?? 150;
      duckUpSmooth = upCurve !== 'linear';
      muteAudio = mute ?? false;
      exclusiveMic = exclusive ?? false;
      pauseMediaDuringDictation = pauseMedia ?? false;
      savedSound = null;
      microphone = device ?? '';
      soundEffectsVolume = savedVolume !== null && savedVolume !== undefined
        ? Math.max(0, Math.min(100, savedVolume))
        : legacySounds === false ? 0 : 100;
      if (savedGain !== null && savedGain !== undefined) {
        micGain = Math.max(1, Math.min(8, savedGain));
        lastSavedMicGain = savedGain;
      } else {
        lastSavedMicGain = null;
      }
      micGainLoaded = true;
      audioSettingsLoadError = false;
    } catch (err) {
      audioSettingsLoadError = true;
      console.error('AudioSection load failed:', err);
    }
  }

  async function retryAudioSettings() {
    if (audioSettingsRetrying) return;
    audioSettingsRetrying = true;
    try { await loadSettings(); }
    finally { audioSettingsRetrying = false; }
  }

  let noiseReductionError = $state(false);
  let echoCancellationError = $state(false);
  let duckUpCurveError = $state(false);
  let duckSettingError = $state(false);
  let exclusiveMicError = $state(false);

  const handleNoiseReduction = booleanSettingHandler('noise_reduction', value => noiseReduction = value, () => noiseReductionError = true);
  const handleEchoCancellation = booleanSettingHandler('echo_cancellation', value => echoCancellation = value, () => echoCancellationError = true);
  const handleMicMuteButton = booleanSettingHandler('mic_mute_button_dictation', value => micMuteButton = value, () => micMuteButtonError = true);
  async function loadEchoProblem() {
    try { echoProblem = await invoke<string | null>('get_echo_cancellation_problem'); }
    catch (err) { console.error('AudioSection: get_echo_cancellation_problem failed:', err); }
  }
  async function saveFade(key: 'duck_fade_down_ms' | 'duck_fade_up_ms', value: number) {
    try { await saveSetting(key, value); duckSettingError = false; }
    catch (err) { duckSettingError = true; console.error(`Saving ${key} failed:`, err); }
  }
  async function setDuckCurve(smooth: boolean) {
    try {
      await saveSetting('duck_fade_up_curve', smooth ? 'smooth' : 'linear');
      duckUpSmooth = smooth;
    } catch (err) {
      duckUpCurveError = true;
      console.error('Saving fade curve failed:', err);
    }
  }
  const handleExclusiveMic = booleanSettingHandler('exclusive_mic', value => exclusiveMic = value, () => exclusiveMicError = true);

  async function saveMicrophone(device: string) {
    const previous = microphone;
    microphone = device;
    try {
      await saveSetting('microphone_device', device || null);
    } catch (err) {
      microphone = previous;
      console.error('save microphone_device failed:', err);
    }
  }

  const isLinuxDesktop = isLinux && !isAndroid;
  const soundSupport = { canLower: isLinuxDesktop, canPause: isWindows || isLinuxDesktop };
  // Linux stores muting as volume 0. Everywhere else it is its own switch.
  const soundVolume = $derived(isLinuxDesktop ? savedDuckTarget : muteAudio ? 0 : 100);
  const soundChoice = $derived(otherSoundChoice({ volume: soundVolume, pauses: pauseMediaDuringDictation }, soundSupport));

  const pauseHelp = `Any app that answers ${isWindows ? 'the Windows media controls' : 'Linux media controls (MPRIS)'}, such as most browsers and music players.`;

  /** What is really saved. Clicks can come faster than saving, so writes take turns and each one saves the newest choice. */
  let savedSound: { volume: number; pauses: boolean } | null = null;
  let soundSaves = Promise.resolve();
  let soundVersion = 0;

  function chooseOtherSound(choice: OtherSound) {
    const next = otherSoundSettings(choice, { volume: soundVolume, pauses: pauseMediaDuringDictation }, lastLowered);
    setOtherSound({ volume: next.volume, pauses: soundSupport.canPause ? next.pauses : pauseMediaDuringDictation });
  }

  function showOtherSound({ volume, pauses }: { volume: number; pauses: boolean }) {
    muteAudio = volume === 0;
    if (isLinuxDesktop) savedDuckTarget = duckTarget = volume;
    if (volume > 0 && volume < 100) lastLowered = volume;
    pauseMediaDuringDictation = pauses;
  }

  function setOtherSound(next: { volume: number; pauses: boolean }) {
    savedSound ??= { volume: soundVolume, pauses: pauseMediaDuringDictation };
    duckSettingError = false;
    showOtherSound(next);
    const version = ++soundVersion;
    soundSaves = soundSaves.then(async () => {
      const wanted = { volume: soundVolume, pauses: pauseMediaDuringDictation };
      try {
        if (wanted.volume !== savedSound!.volume) {
          if (isLinuxDesktop) await saveSetting('duck_target', wanted.volume);
          else await saveSetting('mute_audio', wanted.volume === 0);
          savedSound!.volume = wanted.volume;
        }
        if (wanted.pauses !== savedSound!.pauses) {
          await saveSetting('pause_media_during_dictation', wanted.pauses);
          savedSound!.pauses = wanted.pauses;
        }
      } catch (err) {
        console.error('Saving the sound choice failed:', err);
        // A newer choice is waiting its turn and is what gets saved next.
        if (version !== soundVersion) return;
        showOtherSound(savedSound!);
        duckSettingError = true;
      }
    });
  }

  async function saveSoundEffectsVolume() {
    try {
      await saveSetting('sound_effects_volume', soundEffectsVolume);
    } catch (err) {
      console.error('save sound_effects_volume failed:', err);
    }
  }

  async function persistMicGain() {
    while (micGainSaving) await micGainSaving;
    if (!micGainLoaded || micGainError) return;
    const value = micGain;
    if (!shouldPersistMicGain(value, lastSavedMicGain, micGainChangedByUser)) return;
    const expected = lastSavedMicGain;
    micGainSaving = (async () => {
      try {
        await saveSettingIfUnchanged('mic_gain', value, { mic_gain: expected });
        lastSavedMicGain = value;
        if (micGain === value) micGainChangedByUser = false;
      } catch (err) {
        micGainError = true;
        console.error('saveMicGain failed:', err);
      }
    })();
    await micGainSaving;
    micGainSaving = null;
  }

  function scheduleMicGainSave() {
    micGainChangedByUser = true;
    if (micGainSaveTimer) clearTimeout(micGainSaveTimer);
    micGainSaveTimer = setTimeout(() => {
      micGainSaveTimer = null;
      void persistMicGain();
    }, 250);
  }

  function saveMicGainOnRelease() {
    micGainChangedByUser = true;
    if (micGainSaveTimer) {
      clearTimeout(micGainSaveTimer);
      micGainSaveTimer = null;
    }
    void persistMicGain();
  }

  onDestroy(() => {
    listeners.dispose();
    reuseDisposed = true;
    if (reuseTimer) clearTimeout(reuseTimer);
    if (micGainSaveTimer) clearTimeout(micGainSaveTimer);
    void persistMicGain();
  });

  loadSettings();
  if (isLinux && !isAndroid) {
    void loadEchoProblem();
    listeners.track(listen<string | null>('verenu:echo-cancellation-problem', event => { echoProblem = event.payload; }));
  }
  void refreshReuseStatus();
</script>

<h2 class="settings-h">Microphone &amp; sound</h2>
{#if (!micGainLoaded && !audioSettingsLoadError) || audioSettingsRetrying}<span class="sr-only" role="status">Loading sound settings…</span>{/if}
{#if audioSettingsLoadError}<div class="load-callout"><Callout severity="error" compact action={{ label: 'Retry', onclick: retryAudioSettings, disabled: audioSettingsRetrying }}>Could not load sound settings. Retry to use these controls.</Callout></div>{/if}
<div class="audio-settings-fields" inert={!micGainLoaded || audioSettingsRetrying} aria-busy={(!micGainLoaded && !audioSettingsLoadError) || audioSettingsRetrying} data-audio-settings>

<MicrophonePicker value={microphone} target="audio-microphone" onselect={saveMicrophone} />
{#if !isAndroid}
  <div class="setting-row full-row" data-setting-target="audio-test"><MicrophoneTest gain={micGain} device={microphone} /></div>
{/if}
<div class="setting-row full-row" data-setting-target="audio-gain">
  <SettingSlider
    bind:value={micGain}
    label="Microphone gain"
    min={1} max={8} step={0.1} decimals={1} suffix="×"
    disabled={!micGainLoaded}
    sliderClass="gain-slider"
    valueClass="gain-value"
    oninput={scheduleMicGainSave}
    onchange={saveMicGainOnRelease}
  >
    {#if micGainError}<div class="row-callout"><Callout severity="error" compact>Could not save microphone gain. Reload this page before trying again.</Callout></div>{/if}
    {#if gainAdvice}
      <div class="row-callout" transition:unfold>
        <Callout severity="warning" compact role="note">{gainAdvice}</Callout>
      </div>
    {/if}
  </SettingSlider>
</div>
<div class="setting-row" data-setting-target="audio-noise">
  <div class="label">Noise reduction</div>
  <Toggle checked={noiseReduction} onchange={handleNoiseReduction} label="Noise reduction" bind:error={noiseReductionError} />
</div>
<h3 class="settings-subhead">Sound while you dictate</h3>
<div class="setting-row wraps" data-setting-target="audio-system-mute">
  <div>
    <div class="label">Music and other sound</div>
  </div>
  <Segmented value={soundChoice} options={otherSoundOptions(soundSupport)} label="Other sound while dictating" onchange={chooseOtherSound} />
  {#if duckSettingError}<div class="span-row"><Callout severity="error" compact>Could not save this. Try again.</Callout></div>{/if}
  {#if soundChoice === 'lower'}
    <div class="span-row lowered" transition:unfold>
      <SettingSlider bind:value={duckTarget} label="Turn down to" ariaLabel="Volume of audio while dictating" min={1} max={99} step={1} suffix="%" sliderClass="sound-volume-slider" valueClass="sound-volume-value" onchange={() => setOtherSound({ volume: duckTarget, pauses: pauseMediaDuringDictation })} />
      <Disclosure label="Fade timing" id="volume-fades-details" bind:open={fadesOpen}>
        <div class="fade-rows">
          <SettingSlider bind:value={duckFadeDown} label="Fade down duration" min={0} max={5000} step={50} suffix=" ms" onchange={() => saveFade('duck_fade_down_ms', duckFadeDown)} />
          <SettingSlider bind:value={duckFadeUp} label="Fade up duration" min={0} max={5000} step={50} suffix=" ms" onchange={() => saveFade('duck_fade_up_ms', duckFadeUp)} />
          <div class="fade-toggle"><div class="label">Smooth fade up</div><Toggle checked={duckUpSmooth} onchange={setDuckCurve} label="Smooth fade up" bind:error={duckUpCurveError} /></div>
        </div>
      </Disclosure>
      <p class="desc">Turning down needs PipeWire's PulseAudio service and pactl.</p>
    </div>
  {/if}
</div>
{#if soundSupport.canPause && (soundChoice === 'lower' || soundChoice === 'mute')}
  <div class="setting-row" data-setting-target="audio-pause-media">
    <div>
      <div class="label">Also pause music and videos <InfoTip text={pauseHelp} label="About Also pause music and videos" /></div>
    </div>
    <Toggle checked={pauseMediaDuringDictation} onchange={pauses => setOtherSound({ volume: soundVolume, pauses })} label="Also pause music and videos" />
  </div>
{/if}

<div class="setting-row full-row" data-setting-target="audio-sounds">
  <SettingSlider bind:value={soundEffectsVolume} label="Sound effects volume" min={0} max={100} step={1} suffix="%" sliderClass="sound-volume-slider" valueClass="sound-volume-value" onchange={saveSoundEffectsVolume} />
</div>

{#if !isAndroid}
<SettingsFold id="audio-more" targets={['audio-echo-cancellation', 'audio-exclusive', 'audio-nvidia-reuse', 'audio-mic-mute-button']} bind:open={moreOpen}>
{#if isLinux && !isAndroid}
  <div class="setting-row" data-setting-target="audio-echo-cancellation">
    <div class="label">Echo cancellation <InfoTip text="Removes what your speakers are playing from the microphone. Needs PipeWire and covers the default output device. Leave this off if your microphone already cancels echo." label="About Echo cancellation" /></div>
    <Toggle checked={echoCancellation} onchange={handleEchoCancellation} label="Echo cancellation" bind:error={echoCancellationError} />
    {#if echoCancellation && echoProblem}
      <div class="span-row" transition:unfold><Callout severity="warning" compact role="note">{echoProblem}</Callout></div>
    {/if}
  </div>
{/if}
{#if isMac}
  <div class="setting-row" data-setting-target="audio-exclusive">
    <div><div class="label">Exclusive microphone access</div></div>
    <Toggle checked={exclusiveMic} onchange={handleExclusiveMic} label="Exclusive microphone access" bind:error={exclusiveMicError} />
  </div>
{/if}
{#if isWindows || (isLinux && !isAndroid)}
  <div class="setting-row" data-setting-target="audio-mic-mute-button">
    <div class="label">Dictate with the mic's mute button <InfoTip text="Mute, then unmute the selected microphone within about 3 seconds to start or stop hands-free dictation. This works with the system mixer and with USB or headset mute buttons. Your hotkey keeps working." label="About dictating with the mic's mute button" /></div>
    <Toggle checked={micMuteButton} onchange={handleMicMuteButton} label="Use microphone mute button for dictation" bind:error={micMuteButtonError} />
  </div>
{/if}

{#if reuseResolved && ((reuseEligible && reuseStatus.state !== 'unavailable') || reuseCleanupOnly)}
  <div class="reuse" data-setting-target="audio-nvidia-reuse" transition:unfold>
    <div class="setting-row">
      {#if reuseCleanupOnly}
        <div><div class="label">Downloaded NVIDIA RE-USE files</div><div class="desc">A compatible NVIDIA GPU is unavailable. You can delete the downloaded files.</div></div>
      {:else}
        <div>
          <div class="label">NVIDIA noise removal (RE-USE) <span class="reuse-tag">Experimental</span></div>
          <div class="desc">{reuseDesc}</div>
        </div>
        <Toggle checked={reuseEnabled} onchange={changeReuse} label="Use NVIDIA RE-USE" disabled={reuseBusy} bind:error={reuseError} />
      {/if}
      {#if reuseBusy}
        <div class="reuse-progress" transition:unfold role="status" aria-live="polite">
          <LocalDownloadProgress stage="downloading" label={reuseProgressLabel} percent={reuseStatus.progress ?? 0} indeterminate={reuseStatus.progress == null} />
          {#if reuseStatus.message}<div class="desc reuse-note">{reuseStatus.message}</div>{/if}
        </div>
      {/if}
    </div>
    {#if reuseEnabled && reuseStatus.state === 'ready'}
      <div class="setting-row">
        <div>
          <div class="label">Real-time RE-USE <span class="reuse-tag">Research</span></div>
          <div class="desc">Cleans audio while you record. NVIDIA allows noncommercial research use only.</div>
        </div>
        <Toggle checked={realtimeEnabled} onchange={changeRealtime} label="Use real-time RE-USE for research" disabled={reuseBusy} bind:error={realtimeError} />
      </div>
      {#if (realtimeEnabled && !realtimeReady) || realtimeSetupError}
        <div class="reuse-extra"><Callout severity="warning" compact title="Real-time model unavailable" action={{ label: 'Retry setup', onclick: retryRealtime }}>Noise reduction uses RNNoise until setup succeeds. Turn off real-time RE-USE to use the existing NVIDIA model.</Callout></div>
      {/if}
    {/if}
    {#if reuseStatus.state === 'error' && !reuseRemoveError && !reuseCleanupOnly}
      <div class="reuse-extra" transition:unfold>
        <Callout severity="error" compact title="NVIDIA RE-USE needs attention" action={{ label: 'Retry setup', onclick: () => changeReuse(true) }} secondaryAction={{ label: 'Check again', onclick: checkReuse }}>{reuseStatus.message}</Callout>
      </div>
    {/if}
    {#if reuseRemoveError}
      <div class="reuse-extra" transition:unfold>
        <Callout severity="error" compact title="Could not delete runtime" onDismiss={() => (reuseRemoveError = '')}>{reuseRemoveError}</Callout>
      </div>
    {/if}
    {#if reuseCanRemove}
      <div class="reuse-actions" transition:unfold>
        {#if reuseConfirmRemove}
          <span class="desc">Delete the downloaded runtime{reuseEnabled ? ' and turn off NVIDIA RE-USE' : ''}?</span>
          <button type="button" class="btn-danger btn-compact" onclick={removeReuse}>Delete files</button>
          <button type="button" class="btn-ghost btn-compact" onclick={() => (reuseConfirmRemove = false)}>Cancel</button>
        {:else}
          <button type="button" class="btn-ghost btn-compact" onclick={() => (reuseConfirmRemove = true)}>Delete downloaded files</button>
        {/if}
      </div>
    {/if}
  </div>
{/if}
</SettingsFold>
{/if}
</div>

<style>
  .audio-settings-fields[inert] { opacity: var(--ui-disabled-opacity); }
  .load-callout { margin-bottom: 16px; }
  .row-callout { width: 100%; margin-top: 12px; }
  .setting-row.full-row { grid-template-columns: minmax(0, 1fr); }
  .span-row { grid-column: 1 / -1; width: 100%; }
  .setting-row.wraps { row-gap: 12px; }
  .lowered { padding-top: 12px; border-top: 1px solid var(--line); }
  .fade-rows { display: grid; gap: 14px; padding: 8px 0 12px; }
  .fade-toggle { display: flex; align-items: center; justify-content: space-between; gap: 24px; }

  .reuse-tag {
    margin-left: 6px;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent-ink);
    font-size: var(--fs-caption);
    font-weight: 500;
    vertical-align: 1px;
  }
  .reuse-progress { grid-column: 1 / -1; margin-top: -12px; width: 100%; }
  /* Four choices need the whole row before the name beside them runs out of room. */
  @container settings-panel (max-width: 540px) {
    .setting-row.wraps.wraps { grid-template-columns: minmax(0, 1fr); gap: 10px; }
    .wraps > :global(.segmented) { justify-self: start; }
  }
  @container settings-panel (max-width: 440px) {
    .reuse > .setting-row:first-child { grid-template-columns: minmax(0, 1fr) auto; align-items: center; column-gap: 16px; }
    .reuse > .setting-row:first-child > :global(.toggle) { justify-self: end; }
    .reuse-progress { margin-top: 0; }
  }
  .reuse-note { margin-top: 6px; }
  .reuse-extra { margin-top: 8px; }
  .reuse-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; margin-top: 8px; }
</style>
