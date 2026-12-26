import { describe, expect, it } from 'vitest';
import type { Hardware } from '../components/settings/modelPresets';
import type { LocalSttModelInfo } from '../tauri';
import { nextDownload, sizeLabel, speechPlan, systemLanguage } from './speechPlan';

const model = (id: string, size_mb: number, extra: Partial<LocalSttModelInfo> = {}) =>
  ({ id, name: id, size_mb, is_downloaded: false, is_downloading: false, ...extra }) as LocalSttModelInfo;
const all = [
  model('parakeet-v3', 456), model('whisper-small', 465), model('sense-voice', 152),
  model('moonshine-small', 99), model('moonshine-tiny', 31), model('canary-180m-flash', 146),
];
const roomy: Hardware = { totalRamMb: 16000, freeRamMb: 9000, gpus: [], unknown: false };
const plan = (language: string, hardware = roomy, models = all, localSupported = true) =>
  speechPlan({ language, hardware, models, localSupported });

describe('speechPlan', () => {
  it('gets English speakers talking on a small model while the good one downloads', () => {
    expect(plan('en')).toEqual({ main: { id: 'parakeet-v3', sizeMb: 456 }, starter: { id: 'moonshine-small', sizeMb: 99 } });
  });

  it('never picks a model that does not understand the language', () => {
    expect(plan('de')).toEqual({ main: { id: 'parakeet-v3', sizeMb: 456 }, starter: null });
    expect(plan('ja')).toEqual({ main: { id: 'sense-voice', sizeMb: 152 }, starter: null });
    expect(plan('hi')?.main.id).toBe('whisper-small');
  });

  it('uses the small model alone when memory is tight', () => {
    const tight = { ...roomy, totalRamMb: 3200 };
    expect(plan('en', tight)).toEqual({ main: { id: 'moonshine-small', sizeMb: 99 }, starter: null });
    expect(plan('hi', tight)).toBeNull();
  });

  it('only uses models the platform offers', () => {
    const phone = { ...roomy, isAndroid: true };
    const offered = all.filter((item) => item.id !== 'whisper-small');
    expect(plan('en', phone, offered)?.main.id).toBe('moonshine-tiny');
    expect(plan('hi', phone, offered)).toBeNull();
  });

  it('uses system speech on an Intel Mac, then Whisper, the only download that runs there', () => {
    expect(plan('en', roomy, all, false)).toEqual({ main: { id: 'whisper-small', sizeMb: 465 }, starter: null });
    expect(plan('en', roomy, all.filter((item) => item.id !== 'whisper-small'), false)).toBeNull();
    const system = model('apple-speech', 0, { engine_type: 'apple_speech', install_kind: 'system_managed' } as Partial<LocalSttModelInfo>);
    expect(plan('en', roomy, [...all, system], false)).toEqual({ main: { id: 'apple-speech', sizeMb: 0 }, starter: null });
  });
});

describe('nextDownload', () => {
  const english = plan('en')!;
  const having = (...ids: string[]) => all.map((item) => ({ ...item, is_downloaded: ids.includes(item.id) }));
  it('fetches the starter, then the main model, then nothing', () => {
    expect(nextDownload(english, having())?.id).toBe('moonshine-small');
    expect(nextDownload(english, having('moonshine-small'))?.id).toBe('parakeet-v3');
    expect(nextDownload(english, having('moonshine-small', 'parakeet-v3'))).toBeNull();
  });
  it('skips the starter when the main model is already here', () => {
    expect(nextDownload(english, having('parakeet-v3'))).toBeNull();
  });
});

describe('systemLanguage', () => {
  it('uses the first language Verenu knows', () => {
    expect(systemLanguage(['de-AT', 'en'])).toBe('de');
    expect(systemLanguage(['eo', 'pt-BR'])).toBe('pt');
    expect(systemLanguage(['nb-NO'])).toBe('no');
    expect(systemLanguage([])).toBe('en');
  });
});

it('writes sizes the way people read them', () => {
  expect(sizeLabel(99)).toBe('99 MB');
  expect(sizeLabel(1708)).toBe('1.7 GB');
});
