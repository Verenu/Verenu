#!/usr/bin/env node
// Dictate in a terminal: node dictate.mjs
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline/promises';
import { Verenu } from '../index.js';

const verenu = new Verenu({
  name: 'Terminal example',
  tokenFile: path.join(os.homedir(), '.verenu-example', 'token'),
});
const terminal = createInterface({ input: process.stdin, output: process.stderr });

try {
  await verenu.connect({
    onCode: (code) => console.error(`Open Verenu and allow "Terminal example" if the code is ${code}.`),
  });
  const dictation = await verenu.start();
  // Also ends when the user stops from Verenu itself.
  await Promise.race([terminal.question('Recording. Press Enter to stop. '), dictation.text]);
  console.log(await dictation.stop().catch(() => dictation.text));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
} finally {
  terminal.close();
}
