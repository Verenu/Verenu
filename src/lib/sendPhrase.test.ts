import { describe, expect, it } from 'vitest';
import { cleanSendPhrase, DEFAULT_SEND_PHRASE, isCommonWord, isSendPhrase } from './sendPhrase';

describe('send phrase', () => {
  it('refuses a phrase without any words', () => {
    for (const text of ['', '   ', ',.!', '…', 'x'.repeat(81)]) expect(isSendPhrase(text), text).toBe(false);
    for (const text of [DEFAULT_SEND_PHRASE, 'abschicken', '送信して', '7']) expect(isSendPhrase(text), text).toBe(true);
    expect(cleanSendPhrase('  ship \n it ')).toBe('ship it');
  });

  it('warns only about a single common word', () => {
    for (const text of ['send', ' Send. ', 'OK', 'Envíalo', 'senden', '送信']) expect(isCommonWord(text), text).toBe(true);
    for (const text of [DEFAULT_SEND_PHRASE, 'send it', 'bananarama', '']) expect(isCommonWord(text), text).toBe(false);
  });
});
