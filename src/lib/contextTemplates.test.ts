import { describe, expect, it } from 'vitest';
import { CONTEXT_TEMPLATES, freeContextName, templateApps } from './contextTemplates';
import { isLikelyValidDomain, normalizeDomainInput } from './contextTargets';

const app = (name: string) => ({ name, exe: name.toLowerCase() });

describe('context templates', () => {
  it('has instructions that fit the field of a group', () => {
    for (const { instructions } of CONTEXT_TEMPLATES) {
      expect(instructions.length).toBeLessThanOrEqual(300);
      expect(instructions.split('\n').every((line) => line.trim() === line && line.endsWith('.'))).toBe(true);
    }
  });

  it('offers sites the website field would accept as typed', () => {
    for (const site of CONTEXT_TEMPLATES.flatMap((template) => template.sites)) {
      expect(normalizeDomainInput(site)).toBe(site);
      expect(isLikelyValidDomain(site)).toBe(true);
    }
  });

  it('finds installed apps by whole words', () => {
    const [email, code, chat] = CONTEXT_TEMPLATES;
    const installed = [app('Thunderbird'), app('Visual Studio Code'), app('Barcode Scanner'), app('Slack'), app('Mailbox Cleaner')];
    expect(templateApps(email, installed).map((item) => item.name)).toEqual(['Thunderbird']);
    expect(templateApps(code, installed).map((item) => item.name)).toEqual(['Visual Studio Code']);
    expect(templateApps(chat, installed).map((item) => item.name)).toEqual(['Slack']);
  });
});

describe('freeContextName', () => {
  it('numbers a name that is taken, without passing the limit', () => {
    expect(freeContextName('Email', [], 30)).toBe('Email');
    expect(freeContextName('Email', ['email', 'Email 2'], 30)).toBe('Email 3');
    expect(freeContextName('x'.repeat(40), ['x'.repeat(30)], 30)).toBe(`${'x'.repeat(28)} 2`);
    expect(Array.from(freeContextName('日本語'.repeat(12), [], 30))).toHaveLength(30);
  });
});
