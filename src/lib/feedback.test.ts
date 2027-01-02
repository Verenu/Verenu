import { describe, expect, it } from 'vitest';
import { feedbackUrl } from './feedback';

const FORM = 'https://forms.example/survey';

describe('feedbackUrl', () => {
  it('sends the app version and OS, and nothing else', () => {
    const url = new URL(feedbackUrl('1.2.3-nightly+45', FORM, 'macOS')!);
    expect(url.origin + url.pathname).toBe(FORM);
    expect([...url.searchParams]).toEqual([['app_version', '1.2.3-nightly+45'], ['os', 'macOS']]);
  });

  it('leaves out details it does not know', () => {
    expect(feedbackUrl('', FORM, null)).toBe(FORM);
  });

  it('has no link without a form', () => {
    expect(feedbackUrl('1.0.0', '', 'Linux')).toBeNull();
  });
});
