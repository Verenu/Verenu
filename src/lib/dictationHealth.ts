import { BUILTIN_PROVIDERS } from './components/settings/builtinProviders';
import { THIS_DEVICE } from './components/settings/dictationRoute';
import { providerDisplayLabel, splitModelId } from './components/settings/models';
import { providerFacts } from './components/settings/providerFacts';
import { cleanupMayBeUsed, hasReadyOfflineSpeech, modelChain, readinessModel, type ReadinessInput } from './dictationReadiness';
import { classifyIpcError, type ErrorKind } from './errors';
import { isAndroid } from './platform';
import type { ProviderId } from './settings';

/** The last dictation that a service or model stopped, kept until one works or its cause changes. */
export type DictationFailure = {
  kind: ErrorKind; provider: ProviderId | null; message: string;
  /** Other models were chosen since. A key that was turned down stays turned down, but it is no longer about the last dictation. */
  earlier?: boolean;
};

export type ProblemFix =
  | { kind: 'connect'; provider: ProviderId; label: string }
  | { kind: 'choose'; label: string }
  | { kind: 'download'; label: string };

export type DictationProblem = {
  /** `blocked` means dictation cannot produce text. `warning` means it still works, but not as chosen. */
  level: 'blocked' | 'warning';
  title: string;
  detail: string;
  provider: ProviderId | null;
  fix: ProblemFix | null;
};

type OutageAlert = { providerId: string; providerName: string };

const PROVIDER_NAMES: Record<string, ProviderId> = {
  groq: 'groq', openai: 'openai', google: 'google', gemini: 'google', assemblyai: 'assemblyai', openrouter: 'openrouter', xai: 'xai',
};

/** Failures that Models & providers can explain and fix. Microphone, storage and typing problems belong elsewhere. */
const MODEL_FAILURES: ReadonlySet<ErrorKind> = new Set<ErrorKind>([
  'auth-401', 'quota', 'missing-key', 'no-backend', 'model-unavailable', 'local-model-missing', 'local-runtime',
  'provider-unavailable', 'provider-response', 'network', 'timeout',
]);

/** Turns an error from the dictation pipeline into something this page can show, or null when it is about something else. */
export function failureFromError(raw: string): DictationFailure | null {
  const { kind, message } = classifyIpcError(raw);
  if (!MODEL_FAILURES.has(kind)) return null;
  const named = raw.match(/provider=([a-z]+)/i)?.[1] ?? raw.match(/\b(Groq|OpenAI|Google|Gemini|AssemblyAI|OpenRouter|xAI)\b/i)?.[1];
  return { kind, message, provider: named ? PROVIDER_NAMES[named.toLowerCase()] ?? null : null };
}

const isCloud = (id: string) => {
  const provider = splitModelId(id)?.provider;
  return !!provider && provider !== 'local' && provider !== 'apple-intelligence';
};

/** What a backup costs while it fills in, or nothing when there is no short true answer. */
function priceOf(provider: ProviderId | null): string {
  if (provider === 'local') return ' That is free.';
  const facts = provider ? providerFacts(provider) : null;
  if (facts?.billing === 'free') return ' It has a free plan.';
  return facts?.cost.startsWith('About $') ? ` It costs a${facts.cost.slice(1)}.` : '';
}

function failureProblem(failure: DictationFailure, speech: ProviderId | null): DictationProblem | null {
  const provider = failure.provider ?? (speech === 'local' ? null : speech);
  const name = provider ? providerDisplayLabel(provider) : 'The service';
  // Without its cleanup service a dictation still works.
  const base = { level: failure.earlier && provider !== speech ? 'warning' as const : 'blocked' as const, provider };
  switch (failure.kind) {
    case 'auth-401':
      return {
        ...base,
        title: `${name} did not accept your API key`,
        detail: `${failure.earlier ? '' : 'Your last dictation failed. '}The key may be mistyped, deleted or expired. A new one fixes it.`,
        fix: provider ? { kind: 'connect', provider, label: 'Replace the key' } : null,
      };
    case 'quota':
      return {
        ...base,
        title: `You reached your ${name} limit`,
        detail: 'Your last dictation failed. Wait for the limit to reset, check your plan, or use something else for now.',
        fix: { kind: 'choose', label: 'Use something else' },
      };
    case 'missing-key':
    case 'no-backend':
    case 'local-model-missing':
      // The readiness check describes these from the current settings.
      return null;
    default:
      return { ...base, level: 'warning', title: 'Your last dictation failed', detail: failure.message, fix: null };
  }
}

/** Nobody has connected, downloaded or chosen anything that can do speech yet, so no service is to blame for that. */
export function notSetUp(input: ReadinessInput): boolean {
  const speech = modelChain('transcription', input);
  return speech.length === 1 && speech[0].id === readinessModel('transcription', null, null, null) && !speech[0].ready
    && !BUILTIN_PROVIDERS.some(provider => provider.transcription && input.keys[provider.id])
    && !(input.customProviders ?? []).some(provider => provider.supports_transcription && (!provider.requires_key || input.keys[provider.id]));
}

/** What to say then. `here` is for the page that has the choices on it. Both details are about as long, so the box keeps its size when a download starts. */
export function setupProblem({ downloading, here }: { downloading: boolean; here: boolean }): DictationProblem {
  return {
    level: downloading ? 'warning' : 'blocked', provider: null, title: 'Dictation is not set up yet',
    detail: downloading ? `Its model is downloading to ${THIS_DEVICE}. When that is done, dictation starts working by itself.`
      : `Choose where it runs${here ? ' below' : ''}: free on ${THIS_DEVICE} after a download, or online with an account.`,
    fix: here || downloading ? null : { kind: 'choose', label: 'Set it up' },
  };
}

/** Everything wrong with how speech becomes text right now, worst first. Empty when all is well. */
export function dictationProblems(
  input: ReadinessInput,
  { failure = null, outages = [] }: { failure?: DictationFailure | null; outages?: OutageAlert[] } = {},
): DictationProblem[] {
  const problems: DictationProblem[] = [];
  const speech = modelChain('transcription', input);
  const main = speech[0];
  const mainProvider = main ? splitModelId(main.id)?.provider ?? null : null;
  const running = speech.find(model => model.ready);
  const runningProvider = running ? splitModelId(running.id)?.provider ?? null : null;
  const label = (provider: ProviderId | null) =>
    provider === 'local' ? THIS_DEVICE : provider ? providerDisplayLabel(provider) : 'your backup';

  if (main && !main.ready) {
    const alsoCleanup = main.needsKey && cleanupMayBeUsed(input) && !modelChain('cleanup', input).some(model => model.ready);
    const covered = running ? ` For now, ${label(runningProvider)} does it instead${alsoCleanup ? ', without cleanup' : ''}.` : '';
    const level = running ? 'warning' as const : 'blocked' as const;
    if (main.needsKey && mainProvider) {
      const name = providerDisplayLabel(mainProvider);
      problems.push({
        level, provider: mainProvider,
        title: `${name} is not connected`,
        detail: running
          ? `${name} should turn your speech into text, but it has no account to use.${covered}`
          : `${name} turns your speech into text. Dictation starts working when you connect an account.`,
        fix: { kind: 'connect', provider: mainProvider, label: `Connect ${name}` },
      });
    } else if (mainProvider === 'local') {
      problems.push({
        level, provider: 'local',
        title: `The speech model is not on ${THIS_DEVICE}`,
        detail: `It has to be downloaded before it can write down what you say.${covered}`,
        fix: { kind: 'download', label: 'Download it' },
      });
    } else {
      problems.push({
        level, provider: mainProvider,
        title: 'Your speech model cannot be used',
        detail: `Choose another one to keep dictating.${covered}`,
        fix: { kind: 'choose', label: 'Choose another' },
      });
    }
  }

  const failed = failure ? failureProblem(failure, mainProvider) : null;
  if (failed && failure?.kind === 'auth-401' && failed.provider === mainProvider && !isAndroid) {
    const other = (task: 'transcription' | 'cleanup') => modelChain(task, input).find(model => model.ready && splitModelId(model.id)?.provider !== mainProvider);
    const instead = other('transcription');
    if (instead) {
      failed.level = 'warning';
      // The dictation that failed is from before this could take over.
      failed.detail = `${failed.detail.replace('Your last dictation failed. ', '')} For now, ${label(splitModelId(instead.id)?.provider ?? null)} does it instead${cleanupMayBeUsed(input) && !other('cleanup') ? ', without cleanup' : ''}.`;
    }
  }
  // A failure about a service nobody uses any more says nothing about the next dictation.
  if (failed && (!failed.provider || [...speech, ...modelChain('cleanup', input)].some(model => splitModelId(model.id)?.provider === failed.provider))) {
    problems.push(failed);
  }

  const outage = outages.find(alert => alert.providerId === mainProvider);
  if (outage && !failed) {
    const backup = speech.slice(1).find(model => model.ready && splitModelId(model.id)?.provider !== mainProvider);
    const backupProvider = backup ? splitModelId(backup.id)?.provider ?? null : null;
    const price = priceOf(backupProvider);
    problems.push({
      level: 'warning', provider: mainProvider,
      title: `${outage.providerName} is having problems`,
      detail: backup
        ? `You do not have to do anything. If ${outage.providerName} fails, ${label(backupProvider)} takes over.${price} Verenu goes back to ${outage.providerName} by itself.`
        : 'The fault is on their side. Dictation may fail until they fix it, and you have no backup.',
      fix: backup ? null : { kind: 'choose', label: 'Use something else' },
    });
  }

  if (input.isOnline === false && running && isCloud(running.id) && !hasReadyOfflineSpeech(input)) {
    problems.push({
      level: 'blocked', provider: runningProvider,
      title: 'You are offline',
      detail: `${label(runningProvider)} runs in the cloud, so dictation starts working again when you reconnect.`,
      fix: { kind: 'choose', label: 'Set up offline use' },
    });
  }

  if (cleanupMayBeUsed(input)) {
    const cleanup = modelChain('cleanup', input);
    const first = cleanup[0];
    if (!cleanup.some(model => model.ready)) {
      const provider = first ? splitModelId(first.id)?.provider ?? null : null;
      // The same missing key is already listed for speech.
      if (!problems.some(problem => problem.fix?.kind === 'connect' && problem.provider === provider)) {
        problems.push({
          level: 'warning', provider,
          title: first?.needsKey && provider ? `${providerDisplayLabel(provider)} is not connected, so cleanup is off` : 'Cleanup is not ready',
          detail: problems.some(problem => problem.level === 'blocked') ? 'Until it is, your words are typed exactly as you said them.'
            : 'Dictation works, but your words are typed exactly as you said them.',
          fix: first?.needsKey && provider
            ? { kind: 'connect', provider, label: `Connect ${providerDisplayLabel(provider)}` }
            : provider === 'local' ? { kind: 'download', label: 'Download it' } : { kind: 'choose', label: 'Choose another' },
        });
      }
    }
  }

  return problems.sort((a, b) => Number(b.level === 'blocked') - Number(a.level === 'blocked'));
}
