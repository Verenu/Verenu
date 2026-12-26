import { isAndroid, isMac } from '../platform';
import { hotkeyLabels } from '../hotkey.svelte';

/** What people call the thing Verenu runs on. */
export const computerWord = isAndroid ? 'phone' : isMac ? 'Mac' : 'computer';

const SYMBOLS: Record<string, string> = { '⌥': 'Option', '⌘': 'Command', '⌃': 'Control', '⇧': 'Shift', '⇪': 'Caps Lock' };

/** The shortcut's keys by name. Not everyone knows which key ⌥ is. */
export const chordNames = () => hotkeyLabels().map((label) => SYMBOLS[label] ?? label);
