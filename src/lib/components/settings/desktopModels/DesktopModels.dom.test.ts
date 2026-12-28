import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('../../../tauri', async (original) => ({ ...(await original<object>()), invoke: (...args: unknown[]) => invoke(...args), listen: async () => () => {}, isTauriRuntime: () => true }));
vi.mock('@tauri-apps/plugin-shell', () => ({ open: vi.fn() }));

import { dictationHealth } from '../../../dictationHealthStore.svelte';
import { localLlmStore } from '../../../localLlmStore.svelte';
import { localSttStore } from '../../../localSttStore.svelte';
import { appStore } from '../../../stores.svelte';
import { presetDownload } from '../presetDownload.svelte';
import DesktopModels from './DesktopModels.svelte';

type Values = Record<string, unknown> & { model_picker: { priority: string; picked: string[] } };
const app = { keys: {} as Record<string, boolean>, settings: {} as Record<string, unknown>, files: new Set<string>(), save: (() => null) as (values: Values) => unknown };
const saves = (): Values[] => invoke.mock.calls.filter(([command]) => command === 'save_model_settings_if_unchanged').map(([, args]) => args.values);
const last = () => saves().slice(-1)[0]!;
const speech = (values = last()) => [values.transcription_default_model, ...values.transcription_fallback_models as string[]];

beforeEach(() => {
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null as unknown, set onfinish(done: () => void) { queueMicrotask(done); } } as unknown as Animation;
  };
  Object.assign(app, {
    keys: { groq: true, openai: true }, files: new Set(), save: () => null,
    settings: { transcription_default_model: 'groq/whisper-large-v3', cleanup_default_model: 'openai/gpt-6-luna', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_fallback_models: ['groq/qwen/qwen3.8-27b'], cleanup_enabled: true, advanced_model_ui: true },
  });
  Object.assign(dictationHealth, { input: null, failure: null, refused: [] });
  Object.assign(appStore, { isOnline: true, providerStatusAlerts: [] });
  localSttStore.models = [];
  localLlmStore.models = [];
  presetDownload.clear();
  invoke.mockReset().mockImplementation(async (command: string, args: { values: Values; modelId: string; provider: string; key: string }) => {
    switch (command) {
      case 'get_all_settings': return structuredClone(app.settings);
      case 'get_api_key_status': return { ...app.keys };
      case 'validate_api_key': return args.key.includes('wrong') ? { status: 'invalid', message: 'This key was not accepted.' } : { status: 'valid', message: '' };
      case 'save_api_key': app.keys[args.provider] = true; return null;
      case 'delete_api_key': app.keys[args.provider] = false; return null;
      case 'save_model_settings_if_unchanged': return app.save(args.values);
      case 'local_models_supported_on_this_platform': return true;
      case 'list_local_stt_models': return [{ id: 'parakeet-v3', name: 'Parakeet V3', size_mb: 456, engine_type: 'parakeet', is_downloaded: app.files.has('parakeet-v3'), is_downloading: false, supported_languages: ['English'] }];
      case 'download_local_stt_model': app.files.add(args.modelId); return null;
      case 'list_local_llm_models': return [];
      case 'get_apple_intelligence_availability': return { state: 'unsupported', available: false, message: '' };
      case 'get_local_llm_runtime_info': return { installed: false, is_downloading: false };
      case 'get_local_transcription_state':
      case 'get_local_llm_state': return { is_downloading: false, downloading_model_id: null };
      default: return null;
    }
  });
});
afterEach(cleanup);

const open = async () => {
  const { container } = render(DesktopModels);
  await waitFor(() => expect(container.querySelector('.models-body:not(.hydrating)')).toBeTruthy());
  return container;
};
const row = (name: RegExp) => screen.getByRole('button', { name });
const paste = (value: string) => {
  const input = screen.getByLabelText<HTMLInputElement>(/API key/);
  input.value = value;
  return fireEvent(input, new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste' }));
};

describe('the desktop Models & providers page', () => {
  it('changes nothing for someone whose order the picker would not have made', async () => {
    app.settings.transcription_default_model = 'openai/gpt-transcribe';
    app.settings.transcription_fallback_models = app.settings.cleanup_fallback_models = [];
    await open();
    row(/^OpenAI\. Speech, GPT Transcribe\. Cleanup, GPT-6 Luna$/);
    expect(row(/^Groq/).getAttribute('aria-label')).toBe('Groq');
    expect(screen.getByRole('radio', { name: 'Balanced' }).getAttribute('aria-checked')).toBe('false');
    expect(screen.getByRole('button', { name: 'Back to automatic' })).toBeTruthy();
    expect(saves()).toEqual([]);
  });

  it('adds no backup after something else was changed and the page is opened again', async () => {
    app.settings.transcription_fallback_models = app.settings.cleanup_fallback_models = [];
    app.settings.cleanup_default_model = 'groq/qwen/qwen3.8-27b';
    app.keys = { groq: true };
    await open();
    expect(screen.getByRole('radio', { name: 'Balanced' }).getAttribute('aria-checked')).toBe('true');
    await fireEvent.click(screen.getByRole('button', { name: /^Cleanup model:/ }));
    await fireEvent.click(screen.getByRole('menuitemradio', { name: 'Off' }));
    await waitFor(() => expect(saves()).toHaveLength(1));
    expect(speech()).toEqual(['groq/whisper-large-v3']);
    Object.assign(app.settings, last());
    cleanup();
    await open();
    row(/^Groq\. Speech, Whisper Large v3$/);
    expect(saves()).toHaveLength(1);
    // Someone who asks for the automatic order gets all of it, and it is kept up from then on.
    await fireEvent.click(screen.getByRole('radio', { name: 'Accuracy' }));
    await waitFor(() => expect(speech()).toEqual(['groq/whisper-large-v3', 'groq/whisper-large-v3-turbo']));
    Object.assign(app.settings, last());
    app.keys = { groq: true, xai: true };
    cleanup();
    await open();
    await waitFor(() => expect(speech()[0]).toBe('xai/grok-voice-transcribe-2.0'));
  });

  it('says who really starts when an older setting puts online models first', async () => {
    app.files.add('parakeet-v3');
    Object.assign(app.settings, { model_selection_mode: 'fastest', transcription_default_model: 'local/parakeet-v3', transcription_fallback_models: ['groq/whisper-large-v3'], cleanup_enabled: false });
    await open();
    row(/^Groq\. Speech, Whisper Large v3$/);
    await fireEvent.click(screen.getByRole('button', { name: /^Speech model:/ }));
    const inMenu = (name: string) => screen.getByRole('menuitemradio', { name }).parentElement!.textContent;
    expect(inMenu('Parakeet V3')).toContain('Chosen');
    expect(inMenu('Whisper Large v3')).toContain('In use');
    await fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    const fastest = screen.getByRole('switch', { name: 'Use the fastest provider' });
    expect(fastest.getAttribute('aria-checked')).toBe('true');
    await fireEvent.click(fastest);
    await waitFor(() => expect(last().model_selection_mode).toBe('manual'));
    expect(row(/^Groq/).getAttribute('aria-label')).toBe('Groq. Backup');
    // Turning it on again would send speech online, so it is not offered.
    expect(screen.queryByRole('switch', { name: 'Use the fastest provider' })).toBeNull();
  });

  it('keeps speech on this computer when an online backup is added while the fastest provider starts', async () => {
    app.files.add('parakeet-v3');
    Object.assign(app.settings, { model_selection_mode: 'fastest', transcription_default_model: 'local/parakeet-v3', transcription_fallback_models: [] });
    await open();
    expect(screen.getByRole('switch', { name: 'Use the fastest provider' }).getAttribute('aria-checked')).toBe('true');
    await fireEvent.click(screen.getByRole('button', { name: /^Speech model:/ }));
    await fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Use Whisper Large v3 Turbo as a backup' }));
    await waitFor(() => expect(speech()).toEqual(['local/parakeet-v3', 'groq/whisper-large-v3-turbo']));
    expect(last().model_selection_mode).toBe('manual');
    await screen.findByText('The fastest provider is no longer used, so speech stays on this computer.');
    await fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
    await waitFor(() => expect(last().model_selection_mode).toBe('fastest'));
    expect(speech()).toEqual(['local/parakeet-v3']);
  });

  it('puts back the exact saved mode with Undo, also one that changes nothing now', async () => {
    app.keys = { groq: true };
    Object.assign(app.settings, { model_selection_mode: 'quality', transcription_default_model: 'groq/made-up', transcription_fallback_models: [], cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: [] });
    await open();
    await fireEvent.click(screen.getByRole('button', { name: 'Back to automatic' }));
    await waitFor(() => expect(last().model_selection_mode).toBe('manual'));
    await fireEvent.click(await screen.findByRole('button', { name: 'Undo' }));
    await waitFor(() => expect(last()).toMatchObject({ model_selection_mode: 'quality', transcription_default_model: 'groq/made-up' }));
  });

  it('does not call an older quality setting the fastest provider while it keeps its order', async () => {
    Object.assign(app.settings, { model_selection_mode: 'quality', cleanup_fallback_models: [] });
    await open();
    row(/^Groq\. Speech, Whisper Large v3$/);
    expect(screen.getByRole('switch', { name: 'Use the fastest provider' }).getAttribute('aria-checked')).toBe('false');
  });

  it('does not start with the fastest provider because one was added', async () => {
    app.keys = { groq: true };
    Object.assign(app.settings, { model_selection_mode: 'fastest', transcription_fallback_models: [], cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: [] });
    await open();
    await fireEvent.click(screen.getByRole('button', { name: /^Add provider/ }));
    await paste('AIza-made-up-key');
    await waitFor(() => expect(speech()).toContain('google/gemini-3.5-flash-lite'));
    expect(last().model_selection_mode).toBe('manual');
    expect(screen.getByRole('radio', { name: 'Balanced' }).getAttribute('aria-checked')).toBe('true');
  });

  it('keeps the keyboard where it was after Back to automatic', async () => {
    app.settings.transcription_default_model = 'openai/gpt-transcribe';
    await open();
    const back = screen.getByRole('button', { name: 'Back to automatic' });
    back.focus();
    await fireEvent.click(back);
    await waitFor(() => expect(back.isConnected).toBe(false));
    expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Advanced options' }));
  });

  it('picks another speech model for each priority, and saves how it was picked', async () => {
    await open();
    await fireEvent.click(screen.getByRole('radio', { name: 'Price' }));
    await waitFor(() => expect(speech()).toEqual(['groq/whisper-large-v3-turbo', 'groq/whisper-large-v3', 'openai/gpt-transcribe']));
    await fireEvent.click(screen.getByRole('radio', { name: 'Accuracy' }));
    await waitFor(() => expect(speech()[0]).toBe('groq/whisper-large-v3'));
    expect(last().model_picker).toMatchObject({ priority: 'accuracy', picked: [] });
    expect(last().cleanup_default_model).toBe('openai/gpt-6-luna');
  });

  it('goes back to what was saved when saving fails', async () => {
    await open();
    app.save = () => { throw new Error('disk full'); };
    await fireEvent.click(screen.getByRole('radio', { name: 'Price' }));
    await screen.findByText('Could not save this choice. Try again.');
    row(/^Groq\. Speech, Whisper Large v3$/);
  });

  it('stops saving once the models were changed somewhere else', async () => {
    const container = await open();
    app.save = () => { throw 'Settings changed while you were editing. Reload them before saving.'; };
    await fireEvent.click(screen.getByRole('radio', { name: 'Price' }));
    const reload = await screen.findByRole('button', { name: 'Reload model settings' });
    expect(container.querySelector('.models-body')?.hasAttribute('inert')).toBe(true);
    app.save = () => null;
    await fireEvent.click(reload);
    await waitFor(() => expect(container.querySelector('.models-body')?.hasAttribute('inert')).toBe(false));
  });

  it('shows who takes over when a provider turns its key down', async () => {
    await open();
    dictationHealth.refused = ['groq'];
    await waitFor(() => row(/^OpenAI\. Speech, GPT Transcribe\. Cleanup, GPT-6 Luna$/));
    row(/^Groq\. Key not accepted$/);
    expect(screen.getByRole('button', { name: 'Replace key for Groq' })).toBeTruthy();
    expect(saves()).toEqual([]);
  });

  it('moves on to another provider when one is removed', async () => {
    await open();
    await fireEvent.click(row(/^Groq/));
    await fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
    await fireEvent.click(within(await screen.findByRole('dialog', { name: 'Remove Groq?' })).getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(speech()).toEqual(['openai/gpt-transcribe']));
    row(/^OpenAI\. Speech, GPT Transcribe/);
    await screen.findByText('Groq is removed.');
  });

  it('does not take the backup for a pick when an edit takes away the picked model', async () => {
    const id = 'custom:12345678-1234-1234-8234-1234567890f1';
    const own = {
      id, name: 'My server', protocol: 'openai', base_url: 'http://127.0.0.1:1/v1', requires_key: false, supports_transcription: true, supports_cleanup: true,
      auth_header: null, extra_headers: {}, body_overrides: null, transcription_models: ['own-speech'], cleanup_models: ['own-chat'],
    };
    Object.assign(app.settings, {
      custom_providers: [own], transcription_default_model: `${id}/own-speech`, transcription_fallback_models: ['openai/gpt-transcribe', 'groq/whisper-large-v3'],
      model_picker: { priority: 'balanced', picked: ['transcription'], saved: { transcription: [`${id}/own-speech`, 'openai/gpt-transcribe', 'groq/whisper-large-v3'], cleanup: [] }, on: { transcription: [], cleanup: [] }, off: { transcription: [], cleanup: [] } },
    });
    const answer = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (command: string, args: { key: string; value: unknown }) => {
      if (command !== 'save_setting' || args.key !== 'custom_providers') return answer(command, args);
      Object.assign(app.settings, { custom_providers: args.value, transcription_default_model: 'openai/gpt-transcribe', transcription_fallback_models: ['groq/whisper-large-v3'] });
      return null;
    });
    await open();
    await fireEvent.click(row(/^My server/));
    await fireEvent.click(screen.getByRole('button', { name: 'Edit' }));
    await fireEvent.click(await screen.findByRole('button', { name: 'Remove own-speech' }));
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('My server saved.');
    expect(app.settings.custom_providers).toMatchObject([{ supports_transcription: false, transcription_models: [] }]);
    await waitFor(() => expect(last().model_picker.picked).not.toContain('transcription'));
    expect(speech().some(model => String(model).startsWith(id))).toBe(false);
  });

  const checked = () => invoke.mock.calls.filter(([command]) => command === 'validate_api_key').map(([, args]) => args.provider);

  it('sends a key nowhere until it is clear whose it is', async () => {
    app.keys = { groq: true };
    await open();
    await fireEvent.click(screen.getByRole('button', { name: /^Add provider/ }));
    for (const key of ['sk-made-up-key-of-somebody', '0123456789abcdef0123456789abcdef']) {
      await paste(key);
      await screen.findByText('Which provider is this key from?');
    }
    await paste('sk-ant-made-up-key');
    await screen.findByText('This key is from Anthropic. Add it under More providers.');
    await fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: /^OpenAI/ }));
    // The key says something else than what was chosen now.
    await paste('xai-made-up-key');
    await screen.findByText('This key is from xAI.');
    expect(checked()).toEqual([]);
    await paste('sk-made-up-key-of-somebody');
    await waitFor(() => expect(checked()).toEqual(['openai']));
  });

  it('uses no other models because a key was replaced', async () => {
    app.settings.transcription_fallback_models = [];
    app.settings.cleanup_fallback_models = [];
    app.settings.cleanup_default_model = 'groq/qwen/qwen3.8-27b';
    app.keys = { groq: true };
    await open();
    await fireEvent.click(row(/^Groq/));
    await fireEvent.click(screen.getByRole('button', { name: 'Replace key' }));
    await waitFor(() => expect(screen.getByRole('dialog', { name: 'Replace Groq key' })).toBeTruthy());
    await paste('gsk_made-up-key');
    await screen.findByText('New Groq key saved.');
    expect(saves()).toEqual([]);
  });

  it('connects a key that is pasted over one that did not work', async () => {
    await open();
    await fireEvent.click(screen.getByRole('button', { name: /^Add provider/ }));
    await paste('AIza-wrong-made-up-key');
    await screen.findByText('This key was not accepted.');
    await paste('AIza-other-made-up-key');
    await waitFor(() => expect(row(/^Gemini/)).toBeTruthy());
    expect(speech()).toContain('google/gemini-3.5-flash-lite');
  });

  it('puts a downloaded model behind the online ones', async () => {
    await open();
    await fireEvent.click(await screen.findByRole('button', { name: 'Download models for this computer' }));
    await waitFor(() => expect(speech()).toEqual(['groq/whisper-large-v3', 'openai/gpt-transcribe', 'local/parakeet-v3']), { timeout: 5000 });
    const backup = await screen.findByRole('switch', { name: 'Use this computer as a backup' });
    expect(backup.getAttribute('aria-checked')).toBe('true');
    await fireEvent.click(backup);
    await waitFor(() => expect(speech()).not.toContain('local/parakeet-v3'));
  });

  it('keeps the pick for a step when backups of it are changed', async () => {
    await open();
    await fireEvent.click(screen.getByRole('button', { name: /^Speech model:/ }));
    await fireEvent.click(screen.getByRole('menuitemradio', { name: 'GPT Transcribe' }));
    await waitFor(() => expect(speech()[0]).toBe('openai/gpt-transcribe'));
    await fireEvent.click(screen.getByRole('button', { name: /^Speech model:/ }));
    await fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Use Whisper Large v3 as a backup' }));
    await waitFor(() => expect(speech()).toEqual(['openai/gpt-transcribe', 'groq/whisper-large-v3-turbo']));
    expect(last().model_picker.picked).toEqual(['transcription']);
  });
});
