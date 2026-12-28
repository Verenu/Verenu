/** What the browser tests of Models & providers share. The settings are saved by the real backend, and everything that needs a key or a download is made up. */

export const provider = {
  id: 'custom:12345678-1234-1234-8234-1234567890f1', name: 'Flow test endpoint',
  protocol: 'openai', base_url: 'http://127.0.0.1:1/v1', requires_key: false,
  supports_transcription: true, supports_cleanup: true, auth_header: null,
  extra_headers: {}, body_overrides: null,
  transcription_models: ['flow-primary', 'flow-secondary'], cleanup_models: ['flow-cleanup'],
};
const base = {
  custom_providers: [], transcription_fallback_models: [], cleanup_fallback_models: [], dual_transcription_enabled: false, cleanup_enabled: true,
  model_selection_mode: 'manual', advanced_model_ui: false, model_picker: null,
};
export const defaults = { ...base, provider_model_cache: {}, transcription_provider: 'groq', cleanup_provider: 'groq', transcription_models_by_provider: {}, cleanup_models_by_provider: {} };
export const keys = [...Object.keys(defaults), 'transcription_default_model', 'cleanup_default_model', 'transcription_model', 'cleanup_model', 'provider_model_cache'];

/** Saves made-up models. `values` wins over the defaults. */
export async function setup(session, values) {
  for (const [key, value] of Object.entries({ ...base, ...values })) await session.invoke('save_setting', { key, value });
}

/**
 * Answers every key, provider and download command in the page itself.
 * `downloaded` lists the on-device models that count as here. Without it the real answer is used.
 */
export async function fakeKeys(page, keyed, { downloaded = null } = {}) {
  const state = {
    keyed: new Set(keyed), downloaded: downloaded && new Set(downloaded), benchmarks: [], catalogs: 0, checked: [],
    /** Set these to change what the next answers are. */
    failSaves: false, failDownload: false, validating: null, validity: { status: 'valid', message: '' }, saving: null, downloading: null,
  };
  // An unanswered request would go on to the real backend at the end, and a real download with it.
  page.heldReplies = [];
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON();
    const reply = body => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
    const fail = error => route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error }) });
    if (command === 'get_api_key_status') return reply(Object.fromEntries(['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai'].map(id => [id, state.keyed.has(id)])));
    if (command === 'validate_api_key') { state.checked.push(args.provider); await state.validating; return reply(state.validity); }
    if (command === 'save_api_key') { state.keyed.add(args.provider); return reply(null); }
    if (command === 'delete_api_key') { state.keyed.delete(args.provider); return reply(null); }
    if (command === 'android_keystore_save' || command.startsWith('plugin:verenu-security|')) return reply({});
    if (command === 'get_provider_model_catalog') { state.catalogs += 1; return fail('offline test'); }
    if (command === 'benchmark_local_models') { state.benchmarks.push(args); return reply({ initial_ms: 1000, warm_ms: 500, cleanup_ms: null, initially_loaded: false }); }
    if (state.downloaded && (command === 'list_local_stt_models' || command === 'list_local_llm_models')) {
      const response = await route.fetch();
      return route.fulfill({ response, json: (await response.json()).map(model => ({ ...model, is_downloaded: state.downloaded.has(model.id), is_downloading: false })) });
    }
    if (state.downloaded && command === 'get_local_llm_runtime_info') {
      const response = await route.fetch();
      return route.fulfill({ response, json: { ...await response.json(), installed: true } });
    }
    if (command === 'download_local_stt_model' || command === 'download_local_llm_model') {
      await state.downloading;
      if (state.failDownload) return fail('no route');
      state.downloaded?.add(args.modelId);
      return reply(null);
    }
    if (state.downloaded && /^delete_local_(stt|llm)_model$/.test(command)) { state.downloaded.delete(args.modelId); return reply(null); }
    if (/^cancel_local_(stt|llm)_model_download$/.test(command)) return reply(null);
    if (command === 'save_model_settings_if_unchanged') {
      const { wait, fail: fails } = state.saving ?? {};
      state.saving = null;
      await wait;
      if (fails || state.failSaves) return fail('disk full');
    }
    return route.fallback();
  });
  return state;
}

/** Puts the settings back. Always call it at the end, also after a failure. */
export async function restore(page, session, before) {
  for (const { release } of page.heldReplies ?? []) release();
  // The page may still be refreshing its model lists. Those replies no longer matter.
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  for (const key of keys) await session.invoke('save_setting', { key, value: before[key] ?? defaults[key] ?? null });
}

/** A promise and the function that ends it, for a reply the test holds back. */
export function held(page) {
  let release;
  const wait = new Promise(resolve => { release = resolve; });
  page.heldReplies.push({ release });
  return { wait, release };
}
