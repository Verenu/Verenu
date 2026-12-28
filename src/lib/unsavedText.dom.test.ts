import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { noteSavedText, watchUnsavedText } from './unsavedText';

const report = vi.fn();
let stop: () => void;

function field(html: string): HTMLInputElement {
  document.body.innerHTML = html;
  return document.body.querySelector('input, textarea')!;
}
function type(target: HTMLInputElement, value: string) {
  target.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
  target.value = value;
  target.dispatchEvent(new Event('input', { bubbles: true }));
}

beforeEach(() => { vi.useFakeTimers(); report.mockReset(); stop = watchUnsavedText(report); });
afterEach(() => { stop(); vi.useRealTimers(); document.body.innerHTML = ''; });

describe('unsaved text', () => {
  it('counts typed text until a save carries it', () => {
    const input = field('<textarea></textarea>');
    type(input, 'Keep it short ');
    expect(report).toHaveBeenLastCalledWith(true);
    noteSavedText('save_setting', { key: 'other', value: 'something else' });
    noteSavedText('test_prompt', { text: 'Keep it short' });
    expect(report).toHaveBeenLastCalledWith(true);
    noteSavedText('update_context', { context: { instructions: 'Keep it short' } });
    expect(report).toHaveBeenLastCalledWith(false);
  });
  it('stops counting when the text is put back, emptied, or its form closes', () => {
    const input = field('<input value="old">');
    type(input, 'old and new');
    type(input, 'old');
    expect(report).toHaveBeenLastCalledWith(false);
    type(input, 'more');
    expect(report).toHaveBeenLastCalledWith(true);
    type(input, '');
    expect(report).toHaveBeenLastCalledWith(false);
    type(input, 'again');
    input.remove();
    vi.advanceTimersByTime(600);
    expect(report).toHaveBeenLastCalledWith(false);
  });
  it.each([
    '<input type="search">', '<input placeholder="Search services">', '<input type="range">',
    '<textarea readonly></textarea>', '<textarea data-throwaway-text></textarea>',
  ])('ignores %s', (html) => {
    type(field(html), '5');
    expect(report).not.toHaveBeenCalled();
  });
});
