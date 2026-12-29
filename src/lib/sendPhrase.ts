/** Keep in step with `DEFAULT_SEND_PHRASE` and `is_valid_send_phrase` in src-tauri/src/data/store. */
export const DEFAULT_SEND_PHRASE = 'okay, send it';
export const SEND_PHRASE_LIMIT = 80;

export const cleanSendPhrase = (text: string) => text.trim().split(/\s+/u).join(' ');

export function isSendPhrase(text: string): boolean {
  const phrase = cleanSendPhrase(text);
  return [...phrase].length <= SEND_PHRASE_LIMIT && /[\p{L}\p{N}]/u.test(phrase);
}

/** Words that often end an ordinary sentence, in the languages people dictate in most. */
const COMMON = new Set((
  'ok okay yes no yeah yep nope sure right good great nice fine cool thanks thank please hi hey hello bye '
  + 'send sent enter submit go going gone done do did it that this there here then now later today tomorrow tonight soon '
  + 'and or but so if too also again back up down in out on off over all more well just know think see me you him her them us '
  + 'stop start end finish finished next new post ship run work time way one thing people message email '
  + 'senden abschicken fertig ja nein danke bitte gut los jetzt morgen heute weiter ende genau '
  + 'enviar envía envíalo envia envie manda listo sí si gracias bien vale ahora mañana hoy ya fin dale '
  + 'envoyer envoie envoyé oui non merci bon bien voilà fini maintenant demain '
  + 'pronto sim não obrigado obrigada agora amanhã hoje feito invia invio fatto grazie adesso domani oggi '
  + 'verstuur verzend klaar nee dank goed nu wyślij gotowe tak nie dzięki teraz отправь отправить готово да нет спасибо всё хорошо '
  + '送信 はい ありがとう 完了 发送 好 好的 完成 谢谢 보내 보내기 완료 네'
).split(' '));

export function isCommonWord(text: string): boolean {
  const words = text.toLowerCase().match(/[\p{L}\p{M}\p{N}'’]+/gu) ?? [];
  return words.length === 1 && COMMON.has(words[0].replace('’', "'"));
}
