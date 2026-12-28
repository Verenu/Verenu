import { describe, expect, it, vi } from 'vitest';
import { tryItReadiness, type TryItReadinessInput } from './tryItReadiness';

vi.mock('../tauri', () => ({ invoke: vi.fn(), listen: vi.fn() }));

const base: TryItReadinessInput = {
  transcriptionModel: 'groq/whisper-large-v3-turbo',
  language: 'en',
  keys: {},
  speechModels: [{ id: 'parakeet-v3', is_downloaded: false, is_downloading: false }],
  speechModelsLoaded: true,
  transcriptionState: { is_downloading: false, downloading_model_id: null },
  downloadErrors: {},
};
const local = { ...base, transcriptionModel: 'local/parakeet-v3' };

describe('tryItReadiness', () => {
  it('asks for a key when the chosen cloud provider has none', () => {
    expect(tryItReadiness(base)).toEqual({ kind: 'needs-key', provider: 'groq' });
    expect(tryItReadiness({ ...base, keys: { openai: true } })).toEqual({ kind: 'needs-key', provider: 'groq' });
  });

  it('is ready once the chosen provider has a key', () => {
    expect(tryItReadiness({ ...base, keys: { groq: true } })).toEqual({ kind: 'ready' });
  });

  it('does not accept a key the provider refused', () => {
    expect(tryItReadiness({ ...base, keys: { groq: true }, rejectedKeyProvider: 'groq' }))
      .toEqual({ kind: 'key-rejected', provider: 'groq' });
  });

  it('accepts a working fallback when the first model cannot run', () => {
    expect(tryItReadiness({ ...base, transcriptionFallbacks: ['openai/gpt-4o-transcribe'], keys: { openai: true } }))
      .toEqual({ kind: 'ready' });
  });

  it('follows an on-device model from missing to ready', () => {
    expect(tryItReadiness(local)).toEqual({ kind: 'needs-download', modelId: 'parakeet-v3' });
    expect(tryItReadiness({ ...local, transcriptionState: { is_downloading: true, downloading_model_id: 'parakeet-v3' } }))
      .toEqual({ kind: 'downloading', modelId: 'parakeet-v3' });
    expect(tryItReadiness({ ...local, speechModels: [{ id: 'parakeet-v3', is_downloaded: true, is_downloading: false }] }))
      .toEqual({ kind: 'ready' });
  });

  it('does not accept an on-device model that cannot understand the chosen language', () => {
    const installed = [{ id: 'parakeet-v3', is_downloaded: true, is_downloading: false }];
    const unsupported = { kind: 'unsupported-language', modelId: 'parakeet-v3' };
    expect(tryItReadiness({ ...local, language: 'ja' })).toEqual(unsupported);
    expect(tryItReadiness({ ...local, language: 'ja', speechModels: installed })).toEqual(unsupported);
    expect(tryItReadiness({ ...local, language: 'de', speechModels: installed })).toEqual({ kind: 'ready' });
  });

  it('does not count another model that is downloading', () => {
    expect(tryItReadiness({ ...local, transcriptionState: { is_downloading: true, downloading_model_id: 'cohere' } }))
      .toEqual({ kind: 'needs-download', modelId: 'parakeet-v3' });
  });

  it('reports a failed starter model, which downloads before the main one', () => {
    expect(tryItReadiness({ ...local, transcriptionFallbacks: ['local/moonshine-small'], downloadErrors: { 'moonshine-small': 'No connection' } }))
      .toEqual({ kind: 'download-failed', modelId: 'moonshine-small', error: 'No connection' });
  });

  it('reports a failed download until a retry starts', () => {
    const failed = { ...local, downloadErrors: { 'parakeet-v3': 'No connection' } };
    expect(tryItReadiness(failed)).toEqual({ kind: 'download-failed', modelId: 'parakeet-v3', error: 'No connection' });
    const starter = { ...local, transcriptionFallbacks: ['local/moonshine-small'], downloadErrors: { 'moonshine-small': 'No connection' } };
    expect(tryItReadiness(starter)).toEqual({ kind: 'download-failed', modelId: 'moonshine-small', error: 'No connection' });
    expect(tryItReadiness({ ...failed, transcriptionState: { is_downloading: true, downloading_model_id: 'parakeet-v3' } }).kind)
      .toBe('downloading');
  });

  it('waits for the model list instead of claiming the model is missing', () => {
    expect(tryItReadiness({ ...local, speechModels: [], speechModelsLoaded: false })).toEqual({ kind: 'checking' });
  });

  it('accepts speech models the system manages itself', () => {
    expect(tryItReadiness({
      ...base,
      transcriptionModel: 'local/apple-speech',
      speechModels: [{ id: 'apple-speech', is_downloaded: false, is_downloading: false, install_kind: 'system_managed' }],
    })).toEqual({ kind: 'ready' });
  });
});
