import { describe, expect, it } from 'vitest';
import { trackViewport, widthClassForDp } from './viewport';

describe('widthClassForDp', () => {
	it.each([
		[360, 'compact'], [599, 'compact'], [600, 'medium'], [839, 'medium'], [840, 'expanded'], [1280, 'expanded'],
		[NaN, 'compact'], [-10, 'compact'],
	])('classifies %d dp as %s', (width, expected) => {
		expect(widthClassForDp(width)).toBe(expected);
	});
});

describe('trackViewport', () => {
	it('emits immediately and on resize without restarting', () => {
		const seen: string[] = [];
		const listeners = new Map<string, () => void>();
		const removed: string[] = [];
		const events = {
			addEventListener: (event: string, cb: () => void) => listeners.set(event, cb),
			removeEventListener: (event: string) => removed.push(event),
		};
		const frames = {
			requestAnimationFrame: (cb: () => void) => {
				cb();
				return 1;
			},
			cancelAnimationFrame: () => {},
		};

		let size = { width: 360, height: 780 };
		const stop = trackViewport(
			() => size,
			(snapshot) => seen.push(snapshot.widthClass),
			events,
			frames,
		);

		size = { width: 1200, height: 800 };
		listeners.get('resize')?.();
		stop();

		expect(seen).toEqual(['compact', 'expanded']);
		expect(removed).toEqual(['resize', 'orientationchange']);
	});
});
