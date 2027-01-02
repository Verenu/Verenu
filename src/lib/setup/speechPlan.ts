import { fitsHardware, supportsLocalLanguage, eligibleSystemSpeechId, type Hardware } from '../components/settings/modelPresets';
import { transcriptionLanguages, type TranscriptionLanguageCode } from '../transcriptionLanguages';
import type { LocalSttModelInfo } from '../tauri';

export type SpeechModel = { id: string; sizeMb: number };

export type SpeechPlan = {
  main: SpeechModel;
  starter: SpeechModel | null;
};

const MAIN_MODELS = ['parakeet-v3', 'moonshine-small', 'sense-voice', 'whisper-small', 'moonshine-tiny'];
const ANDROID_MAIN_MODELS = ['moonshine-tiny', 'sense-voice', 'canary-180m-flash'];
const INTEL_MAC_MODEL = 'whisper-small';
const STARTER_MODEL = 'moonshine-small';
const STARTER_WORTH_MB = 250;

export function speechPlan(input: {
  language: string;
  hardware: Hardware;
  models: LocalSttModelInfo[];
  localSupported: boolean;
}): SpeechPlan | null {
  const options = { language: input.language, localModels: input.models };
  const usable = (id: string): SpeechModel | null => {
    const model = input.models.find((candidate) => candidate.id === id);
    return model && supportsLocalLanguage(id, options) && fitsHardware(input.hardware, [model.size_mb])
      ? { id, sizeMb: model.size_mb }
      : null;
  };
  if (!input.localSupported) {
    const system = eligibleSystemSpeechId(options);
    const main = system ? { id: system, sizeMb: 0 } : usable(INTEL_MAC_MODEL);
    return main && { main, starter: null };
  }
  const order = input.hardware.isAndroid ? ANDROID_MAIN_MODELS : MAIN_MODELS;
  const main = order.map(usable).find((model) => model !== null) ?? null;
  if (!main) return null;
  const starter = main.sizeMb >= STARTER_WORTH_MB ? usable(STARTER_MODEL) : null;
  return { main, starter };
}

const installed = (id: string, models: LocalSttModelInfo[]) =>
  models.some((model) => model.id === id && (model.is_downloaded || model.install_kind === 'system_managed'));

export function nextDownload(plan: SpeechPlan, models: LocalSttModelInfo[]): SpeechModel | null {
  if (installed(plan.main.id, models)) return null;
  if (plan.starter && !installed(plan.starter.id, models)) return plan.starter;
  return plan.main;
}

export function systemLanguage(preferred: readonly string[] = typeof navigator === 'undefined' ? [] : navigator.languages): TranscriptionLanguageCode {
  for (const tag of preferred) {
    const code = tag.toLowerCase().split(/[-_]/)[0];
    const known = code === 'nb' || code === 'nn' ? 'no' : code === 'fil' ? 'tl' : code;
    const match = transcriptionLanguages.find((language) => language.code === known);
    if (match) return match.code;
  }
  return 'en';
}

export function sizeLabel(mb: number): string {
  return mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${mb} MB`;
}
