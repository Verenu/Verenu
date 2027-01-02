import assert from 'node:assert/strict';

export function connect(access) {
  const base = new URL(access.localAccessUrl).origin;
  const request = (route, init = {}) => fetch(`${base}/__verenu_dev${route}`, { signal: AbortSignal.timeout(120_000), ...init, headers: { Authorization: `Bearer ${access.token}`, ...init.headers } });
  const invoke = async (command, args = {}) => {
    const response = await request('/invoke', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ command, args }) });
    const body = await response.json();
    assert.equal(response.status, 200, `${command}${args.key ? ` (${args.key})` : ''}: ${body?.error ?? ''}`);
    return body;
  };
  return { base, request, invoke };
}
