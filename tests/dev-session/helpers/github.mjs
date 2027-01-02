import { createHash } from 'node:crypto';
import http from 'node:http';

/** A GitHub on this computer, for `VERENU_DEV_GITHUB`. Tests never ask the real one. */
export async function startGithub() {
  const github = { asked: [], limit: null, latest: null, releases: [], signIn: signInPages() };
  const server = http.createServer(async (request, response) => {
    const url = new URL(request.url, 'http://127.0.0.1');
    github.asked.push(url.pathname);
    const send = (status, headers = {}, body = '') => response.writeHead(status, headers).end(body);
    const signIn = await github.signIn.answer(request, url.pathname);
    if (signIn) return send(signIn.status ?? 200, { 'Content-Type': 'application/json' }, JSON.stringify(signIn.body ?? null));
    if (github.limit) return send(github.limit.status, github.limit.headers);
    const path = url.pathname.replace('/Verenu/Verenu/releases', '');
    if (path === '/latest' && github.latest) return send(302, { Location: `https://github.com/Verenu/Verenu/releases/tag/${github.latest}` });
    if (path === '.atom') {
      const entry = ({ version }) => `<entry><link rel="alternate" type="text/html" href="https://github.com/Verenu/Verenu/releases/tag/Verenu-${version}"/><title>Verenu ${version}</title><content type="html">&lt;h2&gt;What&#39;s New&lt;/h2&gt;&lt;ul&gt;&lt;li&gt;A change&lt;/li&gt;&lt;/ul&gt;</content></entry>`;
      return send(200, { ETag: '"1"' }, `<?xml version="1.0"?><feed>${github.releases.map(entry).join('')}</feed>`);
    }
    const release = github.releases.find(({ version }) => path === `/download/Verenu-${version}/SHA256SUMS.txt`);
    if (release) return send(200, {}, release.files.map((file) => `${createHash('sha256').update(file).digest('hex')}  ${file}\n`).join(''));
    const user = url.pathname.match(/^\/users\/([a-z0-9-]+)\/contributions$/i);
    if (user) return send(200, { 'Content-Type': 'text/html' }, calendar(url.searchParams.get('from'), url.searchParams.get('to')));
    return send(404);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  github.url = `http://127.0.0.1:${server.address().port}`;
  /** What was asked since the last call. */
  github.requests = () => github.asked.splice(0);
  github.stop = () => { server.closeAllConnections(); server.close(); };
  return github;
}

/** In every made-up token, so a test can look for it anywhere. */
export const CANARY = 'CaNaRy';
/** More than anybody does in a day. */
export const PRIVATE_COUNT = 79193;
export const USER_CODE = 'WXYZ-7K2M';

/** GitHub's sign-in, as documented: refresh tokens work once, and revoked tokens are refused. */
function signInPages() {
  const pages = { approved: false, denied: false, account: { id: 583231, login: 'octo-fixture' }, revokeStatus: 202, interval: 5, sent: [], access: new Set(), refresh: new Set(), revoked: [] };
  let made = 0;
  const grant = () => {
    made += 1;
    const [access, refresh] = [`gho_${CANARY}access${made}`, `ghr_${CANARY}refresh${made}`];
    pages.access.add(access);
    pages.refresh.add(refresh);
    return { access_token: access, expires_in: 28800, refresh_token: refresh, refresh_token_expires_in: 15897600, token_type: 'bearer', scope: 'read:user,offline_access' };
  };
  pages.answer = async (request, path) => {
    if (!['/login/device/code', '/login/oauth/access_token', '/graphql', '/credentials/revoke'].includes(path)) return null;
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const body = Buffer.concat(chunks).toString();
    pages.sent.push({ path, body, authorization: request.headers.authorization ?? null });
    if (path === '/login/device/code') return { body: { device_code: `${CANARY}devicecode`, user_code: USER_CODE, verification_uri: 'https://github.com/login/device', expires_in: 900, interval: pages.interval } };
    if (path === '/login/oauth/access_token') {
      const fields = new URLSearchParams(body);
      if (fields.get('grant_type') === 'refresh_token') return { body: pages.refresh.delete(fields.get('refresh_token')) ? grant() : { error: 'bad_refresh_token' } };
      return { body: pages.denied ? { error: 'access_denied' } : pages.approved ? grant() : { error: 'authorization_pending' } };
    }
    if (path === '/graphql') {
      if (!pages.access.has((request.headers.authorization ?? '').replace('Bearer ', ''))) return { status: 401, body: {} };
      const { from, to } = JSON.parse(body).variables;
      const contributionDays = [];
      for (let day = new Date(from); day <= new Date(to); day.setUTCDate(day.getUTCDate() + 1)) contributionDays.push({ date: day.toISOString().slice(0, 10), contributionCount: PRIVATE_COUNT });
      return { body: { data: { viewer: { databaseId: pages.account.id, login: pages.account.login, contributionsCollection: { contributionCalendar: { weeks: [{ contributionDays }] } } } } } };
    }
    if (pages.revokeStatus === 202) for (const token of JSON.parse(body).credentials) { pages.access.delete(token); pages.refresh.delete(token); pages.revoked.push(token); }
    return { status: pages.revokeStatus };
  };
  return pages;
}

function calendar(from, to) {
  const cells = [];
  for (let day = new Date(`${from}T12:00:00Z`); day.toISOString().slice(0, 10) <= to; day.setUTCDate(day.getUTCDate() + 1)) {
    const date = day.toISOString().slice(0, 10);
    const name = `${day.toLocaleString('en-US', { month: 'long', timeZone: 'UTC' })} ${day.getUTCDate()}th`;
    cells.push(`<td class="ContributionCalendar-day" data-date="${date}" data-level="1" id="day-${date}"></td><tool-tip for="day-${date}">2 contributions on ${name}.</tool-tip>`);
  }
  return `<table><tr>${cells.join('')}</tr></table>`;
}

/** Counts what would have left this computer, and refuses it. */
export async function startProxy() {
  const hosts = [];
  const server = http.createServer((request, response) => { hosts.push(request.url); response.writeHead(403).end(); });
  server.on('connect', (request, socket) => { hosts.push(request.url); socket.on('error', () => {}); socket.end('HTTP/1.1 403 Forbidden\r\n\r\n'); });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const url = `http://127.0.0.1:${server.address().port}`;
  return {
    hosts,
    environment: { HTTPS_PROXY: url, https_proxy: url, NO_PROXY: '127.0.0.1,localhost', no_proxy: '127.0.0.1,localhost' },
    stop: () => { server.closeAllConnections(); server.close(); },
  };
}
