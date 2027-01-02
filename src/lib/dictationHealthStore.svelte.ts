import { dictationProblems, failureFromError, type DictationFailure, type DictationProblem } from './dictationHealth';
import { splitModelId } from './components/settings/models';
import { modelChain, type ReadinessInput } from './dictationReadiness';
import { loadReadinessInput } from './readinessInput';
import type { ProviderId } from './settings';
import { appStore } from './stores.svelte';
import { listen } from './tauri';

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
  const able = new Set(dictationHealth.input ? modelChain('transcription', dictationHealth.input).filter(model => model.ready).map(model => splitModelId(model.id)?.provider) : []);
  if (able.size === 1) dictationHealth.refused = dictationHealth.refused.filter(id => !able.has(id));
}

export function catchUpWithDictations({ failure, transcribed }: { failure: string | null; transcribed: boolean }): void {
  if (transcribed) worked();
  if (failure !== null) failed(failureFromError(failure));
}

export function startDictationFailureTracking(): () => void {
  let stopped = false;
  const stops: (() => void)[] = [];
  const track = (promise: Promise<() => void>) => void promise.then(stop => { if (stopped) stop(); else stops.push(stop); }).catch(() => {});
  let lastDictationFailure: { failure: DictationFailure | null; at: number } | null = null;
  track(listen<string>('verenu:error', event => {
    lastDictationFailure = { failure: failureFromError(event.payload ?? ''), at: Date.now() };
  }));
  track(listen('verenu:pipeline-failed', () => {
    if (lastDictationFailure && Date.now() - lastDictationFailure.at < 5000) failed(lastDictationFailure.failure);
    lastDictationFailure = null;
  }));
  track(listen('verenu:transcribed', worked));
  const clear = () => { dictationHealth.failure = null; };
  const onKey = (event: Event) => {
    clear();
    const provider = (event as CustomEvent<{ provider?: ProviderId } | null>).detail?.provider;
    dictationHealth.refused = dictationHealth.refused.filter(id => id !== provider);
  };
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
