import { dictationProblems, failureFromError, type DictationFailure, type DictationProblem } from './dictationHealth';
import { splitModelId } from './components/settings/models';
import { modelChain, type ReadinessInput } from './dictationReadiness';
import { loadReadinessInput } from './readinessInput';
import type { ProviderId } from './settings';
import { appStore } from './stores.svelte';
import { listen } from './tauri';

/** What the last check read, why the last dictation failed, and whose key was turned down. Change it only through this module. */
export const dictationHealth = $state<{ input: ReadinessInput | null; failure: DictationFailure | null; refused: ProviderId[]; checked: boolean }>({ input: null, failure: null, refused: [], checked: false });
let sequence = 0;

export function currentProblems(): DictationProblem[] {
  if (!dictationHealth.input) return [];
  return dictationProblems({ ...dictationHealth.input, isOnline: appStore.isOnline }, {
    failure: dictationHealth.failure,
    outages: appStore.providerStatusAlerts,
  });
}

export async function refreshDictationHealth(): Promise<void> {
  const current = ++sequence;
  try {
    const input = await loadReadinessInput(appStore.isOnline);
    if (current === sequence) dictationHealth.input = input;
  } catch (error) {
    console.warn('read dictation readiness failed', error);
  }
  if (current === sequence) dictationHealth.checked = true;
}

function failed(failure: DictationFailure | null) {
  dictationHealth.failure = failure;
  const provider = failure?.kind === 'auth-401' ? failure.provider : null;
  if (provider && !dictationHealth.refused.includes(provider)) dictationHealth.refused.push(provider);
}

function worked() {
  dictationHealth.failure = null;
  // Only one provider could have done it, so its key works again.
  const able = new Set(dictationHealth.input ? modelChain('transcription', dictationHealth.input).filter(model => model.ready).map(model => splitModelId(model.id)?.provider) : []);
  if (able.size === 1) dictationHealth.refused = dictationHealth.refused.filter(id => !able.has(id));
}

/** Applies what happened while the main window was closed. The last result counts. */
export function catchUpWithDictations({ failure, transcribed }: { failure: string | null; transcribed: boolean }): void {
  if (transcribed) worked();
  if (failure !== null) failed(failureFromError(failure));
}

/** Remembers why dictation failed, so Settings can still explain it after the message has gone. */
export function startDictationFailureTracking(): () => void {
  let stopped = false;
  const stops: (() => void)[] = [];
  const track = (promise: Promise<() => void>) => void promise.then(stop => { if (stopped) stop(); else stops.push(stop); }).catch(() => {});
  // Downloads and other features report through the same error event. Only one that a failed dictation follows counts.
  let last: { failure: DictationFailure | null; at: number } | null = null;
  track(listen<string>('verenu:error', event => {
    last = { failure: failureFromError(event.payload ?? ''), at: Date.now() };
  }));
  track(listen('verenu:pipeline-failed', () => {
    if (last && Date.now() - last.at < 5000) failed(last.failure);
    last = null;
  }));
  track(listen('verenu:transcribed', worked));
  const clear = () => { dictationHealth.failure = null; };
  // A key that was turned down is still no good after other models were chosen, only after it was replaced.
  const onKey = (event: Event) => {
    clear();
    const provider = (event as CustomEvent<{ provider?: ProviderId } | null>).detail?.provider;
    dictationHealth.refused = dictationHealth.refused.filter(id => id !== provider);
  };
  // A new key or another model removes the cause. The next dictation says whether it helped.
  window.addEventListener('verenu:api-key-saved', onKey);
  window.addEventListener('verenu:api-key-deleted', onKey);
  window.addEventListener('verenu:models-changed', clear);
  return () => {
    stopped = true;
    stops.forEach(stop => stop());
    window.removeEventListener('verenu:api-key-saved', onKey);
    window.removeEventListener('verenu:api-key-deleted', onKey);
    window.removeEventListener('verenu:models-changed', clear);
  };
}

const REFRESH_ON_WINDOW = ['focus', 'verenu:api-key-saved', 'verenu:api-key-deleted', 'verenu:setting-saved', 'verenu:context-saved'];
const REFRESH_ON_BACKEND = [
  'verenu:settings-imported',
  'local-stt-model-download-complete', 'local-stt-model-deleted',
  'local-llm-model-download-complete', 'local-llm-model-deleted',
  'local-llm-runtime-download-complete', 'local-llm-runtime-deleted',
];

/** Keeps the check current while Settings is open. */
export function watchDictationHealth(): () => void {
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stops: (() => void)[] = [];
  const refreshSoon = () => {
    clearTimeout(timer);
    timer = setTimeout(() => void refreshDictationHealth(), 60);
  };
  void refreshDictationHealth();
  REFRESH_ON_WINDOW.forEach(name => window.addEventListener(name, refreshSoon));
  for (const name of REFRESH_ON_BACKEND) {
    void listen(name, refreshSoon).then(stop => { if (stopped) stop(); else stops.push(stop); }).catch(() => {});
  }
  return () => {
    stopped = true;
    clearTimeout(timer);
    REFRESH_ON_WINDOW.forEach(name => window.removeEventListener(name, refreshSoon));
    stops.forEach(stop => stop());
  };
}
