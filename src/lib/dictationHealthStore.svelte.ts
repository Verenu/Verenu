import { dictationProblems, failureFromError, notSetUp, setupProblem, type DictationFailure, type DictationProblem } from './dictationHealth';
import { splitModelId } from './components/settings/models';
import { presetDownload } from './components/settings/presetDownload.svelte';
import type { ReadinessInput } from './dictationReadiness';
import { phone } from './phone/phone.svelte';
import { loadReadinessInput } from './readinessInput';
import type { ProviderId } from './settings';
import { appStore } from './stores.svelte';
import { listen } from './tauri';

/** What the last check read, why the last dictation failed, and whose key was turned down. Change it only through this module. */
export const dictationHealth = $state<{ input: ReadinessInput | null; failure: DictationFailure | null; refused: ProviderId[]; checked: boolean }>({ input: null, failure: null, refused: [], checked: false });
let sequence = 0;

/** A page that changes the models itself can pass what is `chosen` now, which the last check does not know yet. */
export function currentProblems(chosen?: ReadinessInput | null): DictationProblem[] {
  const input = chosen ?? dictationHealth.input;
  if (!input) return [];
  if (!chosen && !phone.on && notSetUp(input)) return [setupProblem({ downloading: !!presetDownload.preset, here: false })];
  const refused = chosenProviders(input).find(id => dictationHealth.refused.includes(id));
  return dictationProblems({ ...input, isOnline: appStore.isOnline }, {
    failure: dictationHealth.failure ?? (refused ? { kind: 'auth-401', provider: refused, message: '', earlier: true } : null),
    outages: appStore.providerStatusAlerts,
  });
}

/** The services that speech and cleanup are set to, without their backups. */
function chosenProviders(input: ReadinessInput): ProviderId[] {
  return [input.transcriptionModel, input.cleanupEnabled ? input.cleanupModel : ''].flatMap(id => splitModelId(id)?.provider ?? []);
}

/** Other models or a new key can remove the cause of a failure. A key that was turned down is still no good until it is `replaced`. */
function settleFailure(replaced: ProviderId | null = null) {
  const { failure, refused } = dictationHealth;
  const add = failure?.kind === 'auth-401' && failure.provider && !refused.includes(failure.provider) ? [failure.provider] : [];
  dictationHealth.refused = [...refused, ...add].filter(id => id !== replaced);
  dictationHealth.failure = null;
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
    if (last && Date.now() - last.at < 5000) dictationHealth.failure = last.failure;
    last = null;
  }));
  track(listen('verenu:transcribed', () => {
    dictationHealth.failure = null;
    const working = dictationHealth.input ? chosenProviders(dictationHealth.input) : [];
    dictationHealth.refused = dictationHealth.refused.filter(id => !working.includes(id));
  }));
  // The next dictation says whether it helped.
  const onKey = (event: Event) => settleFailure((event as CustomEvent<{ provider?: ProviderId } | null>).detail?.provider ?? null);
  const onModels = () => settleFailure();
  window.addEventListener('verenu:api-key-saved', onKey);
  window.addEventListener('verenu:api-key-deleted', onKey);
  window.addEventListener('verenu:models-changed', onModels);
  return () => {
    stopped = true;
    stops.forEach(stop => stop());
    window.removeEventListener('verenu:api-key-saved', onKey);
    window.removeEventListener('verenu:api-key-deleted', onKey);
    window.removeEventListener('verenu:models-changed', onModels);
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
