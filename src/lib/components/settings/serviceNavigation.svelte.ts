import { openSetupSettings } from '../../settingsNavigation';

/** Asks Models & providers to open one row, from an error elsewhere in the app. */
export const serviceNavigation = $state<{ id: string | null; nonce: number }>({ id: null, nonce: 0 });

export function openService(id: string | null): void {
  serviceNavigation.id = id;
  serviceNavigation.nonce += 1;
  openSetupSettings('models');
}
