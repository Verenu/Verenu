import { invoke, listen } from './tauri';
import { isLinuxDesktop } from './platform';
import { formatIpcError } from './errors';

export type ShortcutStatus = {
  id: 'dictation' | 'copy' | 'capture' | 'cancel' | 'handsfree';
  requested: string;
  active: string | null;
  codes: string[];
  note: string | null;
  conflict: { trigger: string; description: string | null; desktop: string; while_holding: boolean } | null;
  can_restart_portal?: boolean;
};

/** The restart itself. Verenu reconnects a few seconds after it, and the status event says so. */
export const portalRestart = $state({ running: false, error: '' });

export async function restartShortcutPortal(): Promise<void> {
  if (portalRestart.running) return;
  portalRestart.running = true;
  portalRestart.error = '';
  try {
    await invoke('restart_shortcut_portal');
    // The retry runs every 5 seconds. Past that, let the user press the button again.
    await new Promise((resolve) => setTimeout(resolve, 8000));
    if (desktopShortcut('dictation')?.can_restart_portal) portalRestart.error = 'Shortcuts are still off. Restart your computer to fix them.';
  } catch (error) {
    portalRestart.error = formatIpcError(error, 'Could not restart the shortcut service');
  } finally {
    portalRestart.running = false;
  }
}

export const shortcutStatus = $state<{ items: ShortcutStatus[] }>({ items: [] });
let listening: Promise<void> | undefined;
let statusRevision = 0;
let loadSequence = 0;

export function desktopShortcut(id: ShortcutStatus['id']): ShortcutStatus | undefined {
  return shortcutStatus.items.find((item) => item.id === id);
}

export async function loadDesktopShortcuts(): Promise<void> {
  if (!isLinuxDesktop) return;
  const sequence = ++loadSequence;
  const revision = statusRevision;
  listening ??= listen<ShortcutStatus[]>('verenu:shortcuts-changed', (event) => {
    statusRevision += 1;
    shortcutStatus.items = Array.isArray(event.payload) ? event.payload : [];
  }).then(() => undefined).catch(() => { listening = undefined; });
  await listening;
  try {
    const items = await invoke<ShortcutStatus[]>('get_shortcut_status');
    if (sequence !== loadSequence || revision !== statusRevision) return;
    shortcutStatus.items = Array.isArray(items) ? items : [];
  } catch {
  }
}
