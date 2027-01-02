import test from 'node:test';
import { runBasicCases } from './helpers/basic-cleanup.mjs';

test("production mention commands preserve consumed sentence state and protected payloads", { timeout: 180_000 }, async () => {
  await runBasicCases([
    [true, 'Hello full stop at sign maria tomorrow', 'Hello. @maria tomorrow'],
    [true, 'ping at sign maria. tomorrow', 'ping @maria. Tomorrow'],
    [true, 'Hello full stop at the rate maria tomorrow', 'Hello. @maria tomorrow'],
    [false, 'ping at sign maria. tomorrow', 'ping at sign maria. tomorrow'],
    [true, '"ping at sign maria. tomorrow"', '"ping at sign maria. tomorrow"'],
    [true, '`ping at sign maria. tomorrow`', '`ping at sign maria. tomorrow`'],
    [true, 'I use app name. tomorrow', 'I use Verenu. Tomorrow'],
    [true, 'I use sentence name tomorrow', 'I use Verenu. Tomorrow'],
    [true, 'new line', '\n'],
    [true, 'say "done." "scratch that" tomorrow', 'say "done." "scratch that" tomorrow'],
  ]);
});
