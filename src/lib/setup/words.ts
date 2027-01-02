import { isAndroid, isMac } from '../platform';
import { hotkeyLabels } from '../hotkey.svelte';

export const computerWord = isAndroid ? 'phone' : isMac ? 'Mac' : 'computer';

const SYMBOLS: Record<string, string> = { '⌥': 'Option', '⌘': 'Command', '⌃': 'Control', '⇧': 'Shift', '⇪': 'Caps Lock' };

export const chordNames = () => hotkeyLabels().map((label) => SYMBOLS[label] ?? label);
