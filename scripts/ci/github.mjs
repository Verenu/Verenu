// The few GitHub API calls the nightly scripts need, with retries for a passing hiccup.
import { appendFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

export function githubClient({ repository = process.env.GITHUB_REPOSITORY, token = process.env.GH_TOKEN, base = process.env.GITHUB_API_URL ?? 'https://api.github.com', send = fetch, wait = sleep } = {}) {
  async function request(path, { method = 'GET', body, tries = 4 } = {}) {
    const url = path.startsWith('http') ? path : `${base}/repos/${repository}/${path}`;
    for (let attempt = 1; ; attempt += 1) {
      let problem;
      try {
        const response = await send(url, {
          method,
          headers: { accept: 'application/vnd.github+json', authorization: `Bearer ${token}`, 'x-github-api-version': '2022-11-28' },
          body: body && JSON.stringify(body),
          signal: AbortSignal.timeout(60_000),
        });
        if (response.ok) return response;
        problem = Object.assign(new Error(`${method} ${path}: HTTP ${response.status}`), { status: response.status });
      } catch (error) { problem = error; }
      const passing = !problem.status || problem.status === 429 || problem.status >= 500;
      if (!passing || attempt >= tries) throw problem;
      await wait(attempt * 5_000);
    }
  }
  const json = async (path, options) => (await request(path, options)).json();
  async function list(path, key) {
    const found = [];
    for (let page = 1; ; page += 1) {
      const body = await json(`${path}${path.includes('?') ? '&' : '?'}per_page=100&page=${page}`);
      const rows = key ? body[key] : body;
      found.push(...rows);
      if (rows.length < 100) return found;
    }
  }
  return {
    json,
    list,
    text: async path => (await request(path)).text(),
    // Never repeated here: a request that failed on the way back may have worked.
    send: async (method, path, body) => { await request(path, { method, body, tries: 1 }); },
  };
}

export function setOutput(name, value) {
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `${name}=${value}\n`);
}
