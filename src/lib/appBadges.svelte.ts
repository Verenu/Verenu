import { invoke, listen } from './tauri';

export const appBadges = $state({ names: {} as Record<string, string>, version: 0 });

async function load(): Promise<void> {
  try {
    appBadges.names = (await invoke<Record<string, string>>('get_app_badge_names')) ?? {};
    appBadges.version += 1;
  } catch (error) {
    console.error('get_app_badge_names failed:', error);
  }
}

export function watchAppBadges(): void {
  void load();
  listen('verenu:app-badges-changed', () => void load()).catch(() => {});
}
