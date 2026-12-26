import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import http from 'node:http';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const accessFile = process.env.VERENU_SESSION_ACCESS_FILE;
const access = JSON.parse(await fs.readFile(accessFile, 'utf8'));
const base = new URL(access.localAccessUrl).origin;
const archive = path.join(path.dirname(accessFile), 'data', 'dictation-archive');

async function request(route, init = {}) {
  return fetch(`${base}/__verenu_dev${route}`, { ...init, headers: { Authorization: `Bearer ${access.token}`, ...init.headers }, signal: AbortSignal.timeout(60_000) });
}
async function invoke(command, args = {}) {
  const response = await request('/invoke', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ command, args }) });
  assert.equal(response.status, 200, command);
  return response.json();
}
function records() {
  const db = new DatabaseSync(path.join(archive, 'archive.db'), { readOnly: true });
  try { return db.prepare('SELECT payload, audio_file FROM records ORDER BY created_at').all().map((row) => ({ ...JSON.parse(row.payload), audio_file: row.audio_file })); }
  finally { db.close(); }
}
async function waitForRecords(count) {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    const { records: saved } = await invoke('get_dictation_archive_status');
    if (saved >= count) return records();
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`The archive never reached ${count} records`);
}

test('the archive records exactly what cleanup was sent, failures, and audio only when asked', { timeout: 180_000 }, async () => {
  const sent = [];
  let failing = false;
  const server = http.createServer(async (req, res) => {
    let body = '';
    for await (const chunk of req) body += chunk;
    res.setHeader('Content-Type', 'application/json');
    if (req.url === '/v1/audio/transcriptions') return res.end(JSON.stringify({ text: 'um send the synthetic report on Tuesday' }));
    sent.push(JSON.parse(body));
    if (failing) { res.statusCode = 400; return res.end(JSON.stringify({ error: { message: 'synthetic rejection' } })); }
    return res.end(JSON.stringify({ choices: [{ message: { content: 'Send the synthetic report on Tuesday.' }, finish_reason: 'stop' }], usage: { prompt_tokens: 321, completion_tokens: 7 } }));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const provider = {
    id: 'custom:87654321-1234-1234-1234-123456789077', name: 'Synthetic archive endpoint', protocol: 'openai',
    base_url: `http://127.0.0.1:${server.address().port}/v1`, requires_key: false, supports_transcription: true, supports_cleanup: true,
    auth_header: null, extra_headers: {}, body_overrides: null, transcription_models: ['speech'], cleanup_models: ['cleanup'],
  };
  const settings = {
    custom_providers: [provider], transcription_default_model: `${provider.id}/speech`, transcription_fallback_models: [],
    cleanup_default_model: `${provider.id}/cleanup`, cleanup_fallback_models: [], dual_transcription_enabled: false,
    cleanup_enabled: true, cleanup_cache_enabled: false, transcription_language: 'en',
  };
  const original = await invoke('get_all_settings');
  let context;
  try {
    for (const [key, value] of Object.entries(settings)) await invoke('save_setting', { key, value });
    context = await invoke('create_context', { name: 'Synthetic archive', tone: 'formal', cleanupIntensity: 'light', customInstructions: 'Keep synthetic wording.', contextualFormattingDisabled: true });
    const audio = await (await request('/fixtures/plain.wav')).arrayBuffer();
    const dictate = () => request(`/audio?context=${context.id}&process=synthetic-archive`, { method: 'POST', body: audio });

    assert.equal((await dictate()).status, 200);
    await new Promise((resolve) => setTimeout(resolve, 500));
    await assert.rejects(fs.stat(archive), 'nothing may be written while the archive is off');

    await invoke('save_setting', { key: 'dictation_archive_enabled', value: true });
    sent.length = 0;
    assert.equal((await dictate()).status, 200);
    const [first] = await waitForRecords(1);
    assert.equal(sent.length, 1);
    assert.equal(first.cleanup_calls.length, 1);
    assert.deepEqual(first.cleanup_calls[0].request, sent[0], 'the recorded body must equal the body received');
    assert.equal(first.cleanup_calls[0].input_tokens, 321);
    assert.equal(first.raw_transcript, 'um send the synthetic report on Tuesday');
    assert.equal(first.output, 'Send the synthetic report on Tuesday.');
    assert.equal(first.provider_transcript, 'um send the synthetic report on Tuesday');
    assert.equal(first.inserted_text, 'Send the synthetic report on Tuesday.');
    assert.equal(first.outcome, 'delivered');
    assert.equal(first.app.process, 'synthetic-archive');
    assert.equal(first.prompt_inputs.intensity, 'light');
    assert.equal(first.prompt_inputs.profile, 'formal');
    assert.match(first.prompt_inputs.instructions, /Keep synthetic wording/);
    assert.ok(first.timings.total_ms > 0);
    assert.deepEqual([first.audio_file, first.missing], [null, ['audio']]);

    await invoke('save_setting', { key: 'dictation_archive_audio_enabled', value: true });
    failing = true;
    await dictate();
    const second = (await waitForRecords(2))[1];
    assert.ok(second.errors.some((error) => error.stage === 'cleanup'), 'the cleanup failure must be recorded');
    assert.ok(second.cleanup_calls.every((call) => call.error));
    assert.ok((await fs.stat(path.join(archive, 'audio', second.audio_file))).size > 1000);

    const imported = await invoke('import_history_to_dictation_archive');
    assert.equal(imported.imported, 1, 'only the dictation from before the archive was on is new');
  } finally {
    server.closeAllConnections();
    server.close();
    await invoke('save_setting', { key: 'dictation_archive_audio_enabled', value: false });
    await invoke('save_setting', { key: 'dictation_archive_enabled', value: false });
    await invoke('delete_dictation_archive');
    if (context) await invoke('delete_context', { contextId: context.id });
    for (const key of Object.keys(settings)) await invoke('save_setting', { key, value: original[key] ?? (Array.isArray(settings[key]) ? [] : null) }).catch(() => {});
  }
});
