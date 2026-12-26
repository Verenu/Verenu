import { invoke, listen } from '../tauri';
import { isAndroid, isMac } from '../platform';
import { formatIpcError } from '../errors';
import { startPolling } from '../polling';
import { ANDROID_PERMISSION_ORDER, parseGrant, REQUIRED_ANDROID_PERMISSIONS, type AndroidPermissionId, type AndroidPermissionSnapshot } from '../android/permissions';

/**
 * `ask`: the system can still show its prompt. `open`: only its Settings page can change it.
 * `managed`: an organisation decides, so there is nothing to press.
 */
export type PermissionState = 'checking' | 'granted' | 'ask' | 'open' | 'managed';
export type SetupPermission = { id: string; name: string; why: string; state: PermissionState; required: boolean };

type MacStatus = 'authorized' | 'not_granted' | 'not_determined' | 'denied' | 'restricted' | 'unknown';
type MacSnapshot = { accessibility: MacStatus; microphone: MacStatus };

const WATCH_MS = 1500;

function macState(id: 'microphone' | 'accessibility', status: MacStatus | undefined): PermissionState {
  switch (status) {
    case undefined: case 'unknown': return 'checking';
    case 'authorized': return 'granted';
    case 'restricted': return 'managed';
    // macOS shows its microphone prompt once. The accessibility one can be raised again.
    case 'not_determined': return 'ask';
    default: return id === 'accessibility' ? 'ask' : 'open';
  }
}

/** What the operating system has to allow before dictation works. Empty on Windows and Linux. */
export class SetupPermissions {
  error = $state('');
  busy = $state<string | null>(null);
  /** The person already went to turn on accessibility, so a missing grant may be a stale one. */
  askedAccessibility = $state(false);
  restarting = $state(false);
  private mac = $state<MacSnapshot | null>(null);
  private android = $state<AndroidPermissionSnapshot | null>(null);
  private generation = 0;

  readonly items = $derived.by((): SetupPermission[] => {
    if (isMac) {
      return [
        { id: 'microphone', name: 'Microphone', why: 'So Verenu can hear you.', state: macState('microphone', this.mac?.microphone), required: true },
        { id: 'accessibility', name: 'Accessibility', why: 'So it can type into your other apps.', state: macState('accessibility', this.mac?.accessibility), required: true },
      ];
    }
    if (!isAndroid) return [];
    const copy: Record<AndroidPermissionId, [string, string]> = {
      microphone: ['Microphone', 'So Verenu can hear you.'],
      accessibility_service: ['Accessibility', 'Shows the Verenu button above your keyboard and types for you.'],
      battery_exemption: ['Battery', 'Stops Android from cutting off long recordings.'],
      notifications: ['Notifications', 'Shows when Verenu is recording.'],
    };
    return ANDROID_PERMISSION_ORDER.map((id) => {
      const grant = this.android?.[id];
      const settingsOnly = id === 'accessibility_service' || id === 'battery_exemption' || grant === 'permanently_denied';
      return {
        id, name: copy[id][0], why: copy[id][1], required: REQUIRED_ANDROID_PERMISSIONS.includes(id),
        state: !grant ? 'checking' : grant === 'granted' ? 'granted' : settingsOnly ? 'open' : 'ask',
      };
    });
  });

  readonly granted = $derived(this.items.every((item) => !item.required || item.state === 'granted'));
  readonly microphoneGranted = $derived(this.items.find((item) => item.id === 'microphone')?.state !== 'open'
    && this.items.find((item) => item.id === 'microphone')?.state !== 'ask');
  readonly known = $derived(this.items.every((item) => item.state !== 'checking'));

  /** Watches for changes made in the system's own settings. Returns the cleanup. */
  watch(): () => void {
    if (!isMac && !isAndroid) return () => {};
    let stopped = false;
    const stops: Array<() => void> = [];
    const refresh = () => { if (document.visibilityState !== 'hidden' && !this.busy) void this.refresh(); };
    const poll = startPolling(async () => refresh(), WATCH_MS, { immediate: true });
    window.addEventListener('focus', refresh);
    document.addEventListener('visibilitychange', refresh);
    if (isAndroid) {
      for (const event of ['verenu:android-permission-snapshot', 'verenu:android-permission-revoked']) {
        void listen(event, refresh).then((stop) => { if (stopped) stop(); else stops.push(stop); }).catch(() => {});
      }
    }
    return () => {
      stopped = true;
      poll.stop();
      window.removeEventListener('focus', refresh);
      document.removeEventListener('visibilitychange', refresh);
      for (const stop of stops) stop();
    };
  }

  async refresh() {
    const generation = ++this.generation;
    try {
      if (isMac) {
        const next = await invoke<MacSnapshot>('get_macos_permission_snapshot', { provider: null });
        if (generation === this.generation) this.mac = next;
      } else if (isAndroid) {
        const next = await invoke<Partial<Record<AndroidPermissionId, string>>>('android_read_permissions');
        if (generation === this.generation) this.applyAndroid(next);
      }
    } catch { /* The next check in a moment tries again. */ }
  }

  private applyAndroid(next: Partial<Record<AndroidPermissionId, string>>) {
    this.android = Object.fromEntries(ANDROID_PERMISSION_ORDER.map((id) => [id, parseGrant(next[id] ?? '')])) as AndroidPermissionSnapshot;
  }

  /** Raises the system prompt, or opens the page where the switch is. */
  async request(id: string) {
    if (this.busy) return;
    this.busy = id;
    this.error = '';
    const generation = ++this.generation;
    try {
      if (isAndroid) {
        await invoke('android_request_permission', { permission: id });
      } else if (id === 'microphone' && this.items.find((item) => item.id === id)?.state === 'open') {
        await invoke('open_microphone_settings');
      } else {
        const command = id === 'microphone' ? 'request_microphone_permission_snapshot' : 'request_accessibility_permission';
        const next = await invoke<MacSnapshot>(command, { provider: null });
        if (generation === this.generation && next) this.mac = next;
      }
    } catch (err) {
      this.error = formatIpcError(err, 'Could not open the system prompt. Open your system settings and allow Verenu there');
    } finally {
      if (id === 'accessibility') this.askedAccessibility = true;
      this.busy = null;
      void this.refresh();
    }
  }

  async openAccessibilitySettings() {
    this.askedAccessibility = true;
    await invoke('open_accessibility_settings').catch((err) => { this.error = formatIpcError(err, 'Could not open System Settings'); });
  }

  /** macOS can keep a grant that belongs to an older copy of the app. Clear it so this copy can be added. */
  async resetStaleGrant() {
    if (!isMac || this.busy) return;
    this.busy = 'accessibility';
    this.error = '';
    try {
      const result = await invoke<{ steps: Array<{ service: string; ok: boolean }> }>('reset_macos_core_permissions');
      if (result.steps.some((step) => !step.ok)) throw new Error('macOS did not reset the old permission');
      await invoke('open_accessibility_settings');
    } catch (err) {
      this.error = formatIpcError(err, 'Could not reset the old permission. Remove Verenu from the Accessibility list, add it again, then restart Verenu');
    } finally {
      this.busy = null;
      void this.refresh();
    }
  }

  restart() {
    this.restarting = true;
    this.error = '';
    setTimeout(() => {
      this.restarting = false;
      this.error = 'Verenu could not restart itself. Quit it and open it again.';
    }, 5000);
    void invoke('restart_app').catch(() => {});
  }
}
