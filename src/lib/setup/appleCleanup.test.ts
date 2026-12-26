import { describe, expect, it, vi } from 'vitest';
import { appleCleanupOffer, appleCleanupReadiness } from './appleCleanup';
import { getProviderLogo } from './ProviderLogos';

vi.mock('../tauri', () => ({ invoke: vi.fn() }));
vi.mock('../platform', () => ({ isAndroid: false }));

const status = (state: string, available = false) => ({ state, available, message: `Message for ${state}` });

describe('Apple Intelligence onboarding offer', () => {
  it('is selectable only when available', () => {
    expect(appleCleanupOffer(status('available', true))).toEqual({ visible: true, selectable: true, reason: '' });
  });
  it.each(['intelligence-disabled', 'model-not-ready'])('shows %s with its reason but cannot be chosen', state => {
    expect(appleCleanupOffer(status(state))).toEqual({ visible: true, selectable: false, reason: `Message for ${state}` });
  });
  it.each(['checking', 'unknown', 'unavailable', 'unsupported-platform', 'unsupported-os', 'device-not-eligible', 'anything-else'])('hides the option for %s', state => {
    expect(appleCleanupOffer(status(state)).visible).toBe(false);
    expect(appleCleanupOffer(status(state, true)).visible).toBe(false);
  });
});

describe('Apple Intelligence readiness after opt-in', () => {
  it('is not a concern until chosen', () => {
    expect(appleCleanupReadiness(false, true, status('model-not-ready'))).toEqual({ ready: true, message: '' });
  });
  it('is not a concern when cleanup will not run, so Off keeps the original behaviour', () => {
    expect(appleCleanupReadiness(true, false, status('model-not-ready'))).toEqual({ ready: true, message: '' });
    expect(appleCleanupReadiness(true, false, status('checking')).ready).toBe(true);
  });
  it('stays ready while available', () => {
    expect(appleCleanupReadiness(true, true, status('available', true)).ready).toBe(true);
  });
  it.each(['intelligence-disabled', 'model-not-ready', 'checking', 'unavailable', 'unsupported-platform'])('blocks a chosen Apple cleanup that is %s instead of falling back', state => {
    const result = appleCleanupReadiness(true, true, status(state));
    expect(result.ready).toBe(false);
    expect(result.message).toContain('Apple Intelligence');
    expect(result.message).toMatch(/Writing style/);
  });
});

describe('Apple Intelligence logo', () => {
  it('renders the bundled official PNG unchanged, with no remote request', () => {
    const svg = getProviderLogo('apple-intelligence');
    expect(svg).toContain('<image');
    expect(svg).not.toMatch(/https?:\/\/(?!www\.w3\.org)/);
    expect(svg).not.toContain('currentColor');
    expect(svg).toMatch(/apple-intelligence[^"]*\.png/);
  });
});
