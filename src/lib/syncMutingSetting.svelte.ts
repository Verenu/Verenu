import { loadSettingsSnapshot, saveSetting } from './settings';

type SyncMutingPersistence = {
  load: () => Promise<boolean | null | undefined>;
  save: (enabled: boolean) => Promise<unknown>;
};

const saved = (key: 'sync_muting_enabled' | 'sync_mute_allowed' | 'sync_pause_media', missing = false): SyncMutingPersistence => ({
  load: async () => (await loadSettingsSnapshot())[key] ?? missing,
  save: (enabled) => saveSetting(key, enabled),
});

export class SyncMutingSetting {
  enabled = $state(false);
  loaded = $state(false);
  loadFailed = $state(false);
  saving = $state(false);
  saveFailed = $state(false);
  flashError = $state(false);

  private readonly persistence: SyncMutingPersistence;
  private loading = false;

  private changes = 0;

  constructor(persistence: SyncMutingPersistence) {
    this.persistence = persistence;
  }

  get disabled(): boolean {
    return !this.loaded || this.saving;
  }

  async load(): Promise<void> {
    if (this.loading || this.loaded) return;
    this.loading = true;
    this.loadFailed = false;
    try {
      this.enabled = (await this.persistence.load()) ?? false;
      this.loaded = true;
    } catch (err) {
      this.loadFailed = true;
      console.error('Failed to load sync muting setting:', err);
    } finally {
      this.loading = false;
    }
  }

  /** Reads the value again, because pairing can change it. The switch stays usable meanwhile. */
  async refresh(): Promise<void> {
    if (!this.loaded) await this.load();
    else {
      const before = this.changes;
      try {
        const value = (await this.persistence.load()) ?? false;
        if (before === this.changes) this.enabled = value;
      } catch (err) {
        console.error('Failed to refresh sync muting setting:', err);
      }
    }
  }

  async setEnabled(value: boolean): Promise<void> {
    if (this.disabled) return;
    this.changes += 1;
    const previous = this.enabled;
    this.enabled = value;
    this.saving = true;
    this.saveFailed = false;
    try {
      await this.persistence.save(value);
    } catch (err) {
      this.enabled = previous;
      this.saveFailed = true;
      this.flashError = true;
      console.error('save sync muting setting failed:', err);
    } finally {
      this.saving = false;
    }
  }
}

/** Shared, so the Sync page and the message after pairing always agree. */
export const muteOthers = new SyncMutingSetting(saved('sync_muting_enabled'));
export const letOthersMute = new SyncMutingSetting(saved('sync_mute_allowed'));
export const pauseMedia = new SyncMutingSetting(saved('sync_pause_media', true));

export const MUTE_OTHERS_LABEL = 'Silence my other devices while I dictate';
export const LET_OTHERS_MUTE_LABEL = 'Let my other devices silence this one';
export const PAUSE_MEDIA_LABEL = 'When this device is silenced';
/** What older versions call the one setting they have for both directions. */
export const OLD_LABEL = 'Mute my other devices while I dictate';
