import { describe, expect, it } from 'vitest';
import { feedbackAvailable, feedbackUrl } from './feedback';

const FORM = 'https://forms.example/survey';

describe('feedbackUrl', () => {
  it('sends the app version and OS, and nothing else', () => {
    const url = new URL(feedbackUrl('0.21.0-beta.1', FORM, 'macOS')!);
    expect(url.origin + url.pathname).toBe(FORM);
    expect([...url.searchParams]).toEqual([['app_version', '0.21.0-beta.1'], ['os', 'macOS']]);
  });

  it('keeps build metadata in a version intact', () => {
    const url = new URL(feedbackUrl('1.2.3-nightly+45', FORM, 'Linux')!);
    expect(url.searchParams.get('app_version')).toBe('1.2.3-nightly+45');
  });

  it('leaves out details it does not know', () => {
    expect(feedbackUrl('', FORM, null)).toBe(FORM);
  });

  it('has no link without a form', () => {
    expect(feedbackUrl('1.0.0', '', 'Linux')).toBeNull();
  });

  it('points at an HTTPS form when one is configured', () => {
    const url = feedbackUrl('1.0.0');
    expect(url !== null).toBe(feedbackAvailable);
    if (url) expect(url).toMatch(/^https:\/\//);
  });
});
