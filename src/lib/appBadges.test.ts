import { afterEach, describe, expect, it } from 'vitest';
import { appBadges } from './appBadges.svelte';
import { appLabel } from './contextsStore.svelte';
import { phoneAppLabel } from './phone/phone.svelte';
import { formatAppLabel } from './views/home/helpers';
import { readableAppName } from './views/insights/appNames';

afterEach(() => { appBadges.names = {}; });

describe('names of apps that only another device has', () => {
  it('are used on every page, whatever the ID looks like', () => {
    appBadges.names = { 'com.example.zhclips': 'Clips', 'cad-suite': 'CAD Suite' };
    for (const label of [formatAppLabel, readableAppName, phoneAppLabel]) {
      expect(label('com.example.zhclips', [])).toBe('Clips');
      expect(label('CAD-Suite', [])).toBe('CAD Suite');
    }
    expect(appLabel('cad-suite')).toBe('CAD Suite');
  });

  it('never replace the name of an app that is installed here', () => {
    appBadges.names = { 'com.example.notes': 'Old name' };
    expect(readableAppName('com.example.notes', [{ exe: 'com.example.notes', name: 'Notes' }])).toBe('Notes');
  });

  it('keep two apps with the same name apart by ID', () => {
    appBadges.names = { 'org.first.notes': 'Notes', 'org.second.notes': 'Notes' };
    expect(readableAppName('org.first.notes', [])).toBe('Notes');
    expect(readableAppName('org.third.jotter', [])).toBe('Jotter');
  });

  it('show markup as text', () => {
    appBadges.names = { odd: '<img src=x>' };
    expect(readableAppName('odd', [])).toBe('<img src=x>');
  });
});
