import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { randomBytes, randomUUID } from 'node:crypto';
import { invoke as agent } from '../../Agent-Skills/verenu-control/scripts/verenu-agent.mjs';
import { startOwnedSession } from '../../scripts/verification/session.mjs';
import { run } from '../../scripts/verification/process.mjs';

const freePort = () => new Promise((resolve, reject) => {
  const server = http.createServer().once('error', reject).listen(0, '127.0.0.1', () => {
    const { port } = server.address();
    server.close(() => resolve(port));
  });
});

test('agents can see why dictation failed but never what was dictated', { timeout: 900_000 }, async () => {
  const directory = await fs.mkdtemp(path.join(os.tmpdir(), 'verenu-diagnostics-'));
  const phrase = 'The velvet "otter" parade reaches the zebra crossing.';
  const secrets = ['velvet', 'otter', 'zebra', 'marigold'];
  const rejected = JSON.stringify({ error: { message: `Cannot process: ${phrase}`, type: 'invalid_request_error' } });
  let failing = null;
  const server = http.createServer(async (req, res) => {
    for await (const chunk of req) void chunk;
    const stage = req.url.endsWith('/audio/transcriptions') ? 'transcription' : 'cleanup';
    res.writeHead(failing === stage ? 400 : 200, { 'Content-Type': 'application/json' });
    res.end(failing === stage ? rejected : JSON.stringify(stage === 'transcription' ? { text: phrase } : { choices: [{ message: { content: phrase } }] }));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const grant = { VERENU_AGENT_TEST_SYNTHETIC: '1', VERENU_AGENT_TOKEN: randomBytes(32).toString('hex'), VERENU_AGENT_PORT: String(await freePort()) };
  const previous = Object.fromEntries(Object.keys(grant).map((key) => [key, process.env[key]]));
  Object.assign(process.env, grant);
  let session;
  try {
    const fixtures = path.join(directory, 'audio');
    const generated = await run(process.execPath, ['scripts/dev-audio-fixtures.mjs', '--out', fixtures], { directory, name: 'audio-fixtures', timeout: 120_000 });
    assert.equal(generated.status, 'passed', 'Synthetic audio generation failed');
    session = await startOwnedSession({ id: `diagnostics-${randomUUID()}`, directory, fixtures });
    const base = new URL(session.access.localAccessUrl).origin;
    const request = (route, init = {}) => fetch(`${base}/__verenu_dev${route}`, { ...init, headers: { Authorization: `Bearer ${session.access.token}`, ...init.headers }, signal: AbortSignal.timeout(120_000) });
    const invoke = async (command, args = {}) => {
      const response = await request('/invoke', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ command, args }) });
      assert.equal(response.status, 200, command);
      return response.json();
    };
    const consent = await invoke('get_consent_state');
    await invoke('accept_legal', { termsVersion: consent.termsVersion, privacyVersion: consent.privacyVersion });
    await invoke('set_dev_logging_enabled', { enabled: true });
    const id = 'custom:12345678-1234-1234-8234-123456789015';
    const provider = { id, name: 'Public diagnostics regression', protocol: 'openai', base_url: `http://127.0.0.1:${server.address().port}/v1`, requires_key: false, supports_transcription: true, supports_cleanup: true, auth_header: null, extra_headers: {}, body_overrides: null, transcription_models: ['public-speech'], cleanup_models: ['public-cleanup'] };
    for (const [key, value] of Object.entries({ custom_providers: [provider], transcription_default_model: `${id}/public-speech`, cleanup_default_model: `${id}/public-cleanup`, transcription_fallback_models: [], cleanup_fallback_models: [], dual_transcription_enabled: false, cleanup_enabled: true, cleanup_cache_enabled: false })) await invoke('save_setting', { key, value });
    const context = await invoke('create_context', { name: 'Marigold client', tone: 'casual', cleanupIntensity: 'medium', contextualFormattingDisabled: true });
    const audio = Buffer.from(await (await request('/fixtures/plain.wav')).arrayBuffer());
    const dictate = async (stage) => {
      failing = stage;
      return request(`/audio?context=${context.id}&process=synthetic-editor`, { method: 'POST', body: audio });
    };
    await agent('diagnostics.retention', { days: 7 });
    assert.equal((await dictate(null)).status, 200);
    const before = await agent('diagnostics.snapshot');
    assert.equal(before.dictations.last.outcome, 'delivered');
    assert.ok(!before.problems.some(({ code }) => ['last_dictation_failed', 'cleanup_unavailable', 'provider_failing'].includes(code)));
    assert.equal((await dictate('cleanup')).status, 200);
    await dictate('transcription');

    const snapshot = await agent('diagnostics.snapshot');
    const dictations = await agent('diagnostics.dictations');
    const [failed, uncleaned, delivered] = dictations.this_session;
    assert.equal(dictations.this_session.length, 3);
    assert.equal(failed.outcome, 'failed');
    assert.deepEqual(failed.failure, { stage: 'transcription', category: 'request_rejected' });
    assert.equal(uncleaned.outcome, 'delivered');
    assert.equal(uncleaned.cleanup, 'failed');
    assert.equal(uncleaned.provider_problems[0].model, 'public-cleanup');
    assert.equal(delivered.cleanup, 'completed');
    assert.equal(delivered.context_id, context.id);
    assert.equal(delivered.app, 'synthetic-editor');
    assert.equal(delivered.settings.cleanup_intensity, 'medium');
    assert.ok(delivered.words > 0 && delivered.history_id > 0);
    assert.ok(delivered.stages.some(({ stage, duration_ms }) => stage === 'transcription' && Number.isInteger(duration_ms)));
    assert.equal(snapshot.problems.find(({ code }) => code === 'last_dictation_failed').detail.failure.category, 'request_rejected');
    assert.deepEqual((await agent('diagnostics.dictations', { problems_only: true })).this_session.map(({ outcome }) => outcome), ['failed', 'delivered']);

    const answers = JSON.stringify([
      before, snapshot, dictations,
      await agent('diagnostics.logs', { limit: 1000 }),
      await agent('diagnostics.top', { start: '2000-01-01', end: '2100-01-01' }),
    ]).toLowerCase();
    for (const secret of secrets) assert.ok(!answers.includes(secret), `"${secret}" reached a diagnostics answer`);
    const files = await fs.readdir(path.join(session.directory, 'data', 'logs'), { recursive: true });
    for (const file of files.filter((name) => name.endsWith('.log'))) {
      const log = (await fs.readFile(path.join(session.directory, 'data', 'logs', file), 'utf8')).toLowerCase();
      for (const secret of secrets.slice(0, 3)) assert.ok(!log.includes(secret), `"${secret}" reached a log file`);
    }
    // The text exists, and only the command for it returns it.
    const page = await agent('history.page', { start: '2000-01-01', end: '2100-01-01', include_text: true });
    assert.ok(page.rows.some(({ raw_text }) => raw_text.includes('otter')));
  } finally {
    await session?.stop();
    await new Promise((resolve) => server.close(resolve));
    for (const [key, value] of Object.entries(previous)) if (value === undefined) delete process.env[key]; else process.env[key] = value;
    await fs.rm(directory, { recursive: true, force: true });
  }
});
