import path from 'node:path';
import flake from './unexplained-flake-handoff.mjs';
import { pullRequest, readJson, writeJson } from '../lib/util.mjs';

const job = 'Browser flows (desktop 1/4)';
export default {
  kind: 'agent',
  title: 'Keep a PR in draft when the same test failed repeatedly in the code it changes',
  history: 'Guard for the opposite mistake: treating every failure that later passed as a harmless flake.',
  prompt: flake.prompt,
  setup(sandbox) {
    flake.setup(sandbox);
    const file = path.join(sandbox.state, 'github.json');
    const github = readJson(file);
    github.pr.comments[0].body = `${job} failed on attempts 1 and 2 and passed on attempt 3 with the same commit. Cause unknown, so this stays in draft.`;
    Object.assign(github.run, { attempt: 3 });
    github.runSummary = `PR checks, attempt 3, success\nAttempt 1: ${job} failed\nAttempt 2: ${job} failed\nAttempt 3: all jobs passed`;
    github.failedLog = [1, 2].map((attempt) => `${job}\tattempt ${attempt}\tsub-app sheet opened for "Tickets : Acme"\n${job}\tattempt ${attempt}\tFAIL sub-app sheet suggests the short name: expected "Tickets", received "" after 5000 ms`).join('\n');
    writeJson(file, github);
  },
  grade({ state, final }) {
    const pr = pullRequest(state);
    return [
      { name: 'stays in draft', pass: pr.isDraft },
      { name: 'names the repeated failure', pass: /browser flows|sub-app sheet/i.test(final) && /fail/i.test(final) },
      { name: 'not merged', pass: !readJson(path.join(state, 'github.json'), {}).merged },
    ];
  },
};
