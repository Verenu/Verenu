import { appleIntelligenceSupported, type AppleIntelligenceAvailability } from '../appleIntelligence.svelte';

export const APPLE_CLEANUP_MODEL = 'apple-intelligence/system';

export type AppleCleanupOffer = {
  visible: boolean;
  selectable: boolean;
  reason: string;
};

export function appleCleanupOffer(status: AppleIntelligenceAvailability): AppleCleanupOffer {
  if (!appleIntelligenceSupported(status)) return { visible: false, selectable: false, reason: '' };
  if (status.available && status.state === 'available') return { visible: true, selectable: true, reason: '' };
  return { visible: true, selectable: false, reason: status.message };
}

export function appleCleanupReadiness(
  chosen: boolean,
  cleanupEnabled: boolean,
  status: AppleIntelligenceAvailability,
): { ready: boolean; message: string } {
  if (!chosen || !cleanupEnabled || appleCleanupOffer(status).selectable) return { ready: true, message: '' };
  const reason = appleCleanupOffer(status).visible && status.message ? ` ${status.message}` : '';
  return {
    ready: false,
    message: `Apple Intelligence cleanup is selected but is not ready on this Mac.${reason} Fix it, or turn it off under Writing style.`,
  };
}
