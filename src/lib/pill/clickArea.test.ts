import { describe, expect, it } from 'vitest';
import { createClickAreaReporter } from './clickArea';

const rect = { x: 137, y: 154, width: 126, height: 32 };

function reporter() {
  const calls: Array<[string, unknown]> = [];
  const waiting: Array<() => void> = [];
  let state = 'handsfree';
  const report = createClickAreaReporter((command, args) => {
    calls.push([command, args]);
    return new Promise<void>((done) => waiting.push(done));
  }, () => state);
  /** Answers every call, one after another. */
  const settle = async () => {
    for (let i = 0; i < 10; i++) {
      waiting.shift()?.();
      await new Promise((done) => setTimeout(done));
    }
  };
  return { report, settle, calls, enter: (next: string) => { state = next; } };
}

describe('the pill click area', () => {
  it('still opens the pill when the same report repeats before the first one lands', async () => {
    const { report, settle, calls } = reporter();
    report({ rect, interactive: true });
    await Promise.resolve();
    report({ rect, interactive: true });
    await settle();
    expect(calls).toEqual([
      ['set_pill_hit_rect', rect],
      ['set_pill_interactive', { interactive: true, expectedState: 'handsfree' }],
    ]);
  });

  it('drops an answer that a newer state replaced', async () => {
    const { report, settle, calls, enter } = reporter();
    report({ rect, interactive: true });
    await Promise.resolve();
    enter('recording');
    report({ rect, interactive: false });
    await settle();
    expect(calls.filter(([command]) => command === 'set_pill_interactive')).toEqual([
      ['set_pill_interactive', { interactive: false, expectedState: 'recording' }],
    ]);
  });

  it('keeps catching clicks where a pressed button was for the length of a double click', async () => {
    const { report, settle, calls, enter } = reporter();
    report({ rect, interactive: true });
    await settle();
    report.press();
    enter('processing');
    const small = { x: 184, y: 154, width: 32, height: 32 };
    report({ rect: small, interactive: false });
    await settle();
    expect(calls.slice(-2)).toEqual([
      ['set_pill_hit_rect', rect],
      ['set_pill_interactive', { interactive: true, expectedState: 'processing' }],
    ]);
    await new Promise((done) => setTimeout(done, 420));
    await settle();
    expect(calls.slice(-2)).toEqual([
      ['set_pill_hit_rect', small],
      ['set_pill_interactive', { interactive: false, expectedState: 'processing' }],
    ]);
  });
});
