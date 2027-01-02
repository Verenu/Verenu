import { describe, expect, it } from 'vitest';
import { isBrowser, isLikelyValidDomain, joinNames, normalizeDomainInput, overlapNotes, type Overlap } from './contextTargets';

describe('website input', () => {
  it('keeps only the host of a pasted address', () => {
    expect(normalizeDomainInput(' https://user@Mail.Google.com:443/mail/u/0?x=1#inbox ')).toBe('mail.google.com');
    expect(normalizeDomainInput('')).toBe('');
  });

  it('accepts real hosts and rejects words, including non-Latin ones', () => {
    for (const host of ['mail.google.com', 'пример.рф', 'xn--e1afmkfd.xn--p1ai', 'a.co']) expect(isLikelyValidDomain(host), host).toBe(true);
    for (const host of ['slack', 'slack.', '.com', 'two words.com', 'a..b']) expect(isLikelyValidDomain(host), host).toBe(false);
  });
});

describe('joinNames', () => {
  it('reads as a sentence at every length', () => {
    expect(joinNames([])).toBe('');
    expect(joinNames(['A'])).toBe('A');
    expect(joinNames(['A', 'B'])).toBe('A and B');
    expect(joinNames(['A', 'B', 'C'])).toBe('A, B, and C');
    expect(joinNames(['A', 'B', 'C', 'D'])).toBe('A, B, and 2 more');
  });
});

describe('isBrowser', () => {
  it('knows the browsers the backend reads addresses from', () => {
    for (const exe of ['firefox', 'chrome.exe', 'Google Chrome.app', 'org.mozilla.firefox', 'vivaldi-stable', 'app.zen_browser.zen', 'msedge.exe', 'io.gitlab.librewolf-community', 'google-chrome-unstable', 'ardia', 'ardia-little', 'dev.ardia.Ardia']) {
      expect(isBrowser(exe), exe).toBe(true);
    }
    for (const exe of ['code', 'zenmonitor', 'slack.exe', 'archive', 'ardia.exe', 'Ardia.app', 'ardia-settings']) expect(isBrowser(exe), exe).toBe(false);
  });
});

describe('overlapNotes', () => {
  const base: Overlap = {
    contexts: [{ id: 1, name: 'Everywhere' }, { id: 2, name: 'Work' }, { id: 3, name: 'Client' }],
    targets: [], websites: [], subApps: [],
  };
  const name = (exe: string) => ({ zed: 'Zed', firefox: 'Firefox' })[exe] ?? exe;

  it('says nothing when no other group fits', () => {
    expect(overlapNotes(2, { ...base, targets: [{ context_id: 2, executable: 'zed' }], subApps: [{ context_id: null, executable: 'zed', label: 'Acme' }] }, name)).toEqual([]);
  });

  it('explains a sub-app from both sides', () => {
    const all = { ...base, targets: [{ context_id: 2, executable: 'Zed' }], subApps: [{ context_id: 3, executable: 'zed', label: 'Acme' }] };
    expect(overlapNotes(2, all, (exe) => name(exe.toLowerCase()))).toEqual(['Acme in Zed uses Client instead.']);
    expect(overlapNotes(3, all, name)).toEqual(['Acme uses this group. The rest of Zed uses Work.']);
  });

  it('explains a website against its browser from both sides', () => {
    const all = { ...base, targets: [{ context_id: 2, executable: 'firefox' }], websites: [{ context_id: 3, domain: 'github.com' }] };
    expect(overlapNotes(2, all, name)).toEqual(['In Firefox, github.com uses Client instead.']);
    expect(overlapNotes(3, all, name)).toEqual(['github.com uses this group. The rest of Firefox uses Work.']);
    const many = { ...all, websites: [...all.websites, { context_id: 3, domain: 'gitlab.com' }] };
    expect(overlapNotes(2, many, name)).toEqual(['In Firefox, websites that belong to another group use that group instead.']);
  });
});
