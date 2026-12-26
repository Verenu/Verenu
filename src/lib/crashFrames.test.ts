import { describe, expect, it } from 'vitest';
import { crashFrames } from './crashFrames';

function thrown(stack: string): Error {
  const error = new Error('dictated words');
  error.stack = stack;
  return error;
}

describe('crashFrames', () => {
  it('reads Windows WebView2 frames without the message or function names', () => {
    const frames = crashFrames(thrown(
      'TypeError: dictated words from sample\n    at saveKey (http://tauri.localhost/assets/App-a1_B.js:12:3456)\n    at http://tauri.localhost/assets/tauri-x.js:1:20',
    ));
    expect(frames).toEqual([
      { chunk: 'App-a1_B.js', line: 12, column: 3456 },
      { chunk: 'tauri-x.js', line: 1, column: 20 },
    ]);
  });

  it('ignores a position written in the message', () => {
    const error = new Error('see http://tauri.localhost/assets/other-b2.js:9:9\nand http://tauri.localhost/assets/other-b2.js:8:8');
    error.stack = `Error: ${error.message}\n    at http://tauri.localhost/assets/App-a1.js:1:20`;
    expect(crashFrames(error)).toEqual([{ chunk: 'App-a1.js', line: 1, column: 20 }]);
  });

  it('reads WebKit frames', () => {
    expect(crashFrames(thrown('saveKey@tauri://localhost/assets/App-a1.js:12:34\n[native code]')))
      .toEqual([{ chunk: 'App-a1.js', line: 12, column: 34 }]);
  });

  it('falls back to the event when there is no stack', () => {
    const event = { filename: 'tauri://localhost/assets/App-a1.js', lineno: 3, colno: 9 };
    expect(crashFrames(undefined, event)).toEqual([{ chunk: 'App-a1.js', line: 3, column: 9 }]);
    expect(crashFrames('dictated words', { filename: 'tauri://localhost/', lineno: 0, colno: 0 })).toEqual([]);
  });

  it('never returns local paths', () => {
    expect(crashFrames(thrown('Error: x\n at C:\\Users\\sample\\app.js:1:2\n at /home/sample/app.js:1:2'))).toEqual([]);
  });
});
