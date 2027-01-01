import { createHash } from 'node:crypto';
import http from 'node:http';

/** A GitHub on this computer, for `VERENU_DEV_GITHUB`. Tests never ask the real one. */
export async function startGithub() {
  const github = { asked: [], limit: null, latest: null, releases: [] };
  const server = http.createServer((request, response) => {
    const url = new URL(request.url, 'http://127.0.0.1');
    github.asked.push(url.pathname);
    const send = (status, headers = {}, body = '') => response.writeHead(status, headers).end(body);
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
