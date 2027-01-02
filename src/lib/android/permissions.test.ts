import { describe, expect, it } from 'vitest';
import {
	missingRequired,
	parseGrant,
	type AndroidPermissionSnapshot,
} from './permissions';

const functional: AndroidPermissionSnapshot = {
	microphone: 'granted',
	accessibility_service: 'granted',
	battery_exemption: 'denied',
	notifications: 'not_asked',
};

describe('missingRequired', () => {
	it('lists missing gates in onboarding order', () => {
		expect(
			missingRequired({
				microphone: 'denied',
				accessibility_service: 'denied',
				battery_exemption: 'granted',
				notifications: 'granted',
			}),
		).toEqual(['microphone', 'accessibility_service']);
		expect(missingRequired(functional)).toEqual([]);
	});
});

describe('parseGrant', () => {
	it('covers Kotlin snake_case and camelCase ids', () => {
		expect(parseGrant('granted')).toBe('granted');
		expect(parseGrant('denied')).toBe('denied');
		expect(parseGrant('permanently_denied')).toBe('permanently_denied');
		expect(parseGrant('permanentlyDenied')).toBe('permanently_denied');
		expect(parseGrant('unexpected')).toBe('not_asked');
	});
});
