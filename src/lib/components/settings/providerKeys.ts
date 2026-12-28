import { formatIpcError } from '../../errors';
import { refreshCatalog } from '../../modelCatalogStore.svelte';
import { isAndroid } from '../../platform';
import type { ProviderId } from '../../settings';
import { invoke } from '../../tauri';
import type { BuiltinProviderId } from './builtinProviders';

export type KeyStatus = Record<ProviderId, boolean>;

/** Which services have a saved key. Only yes or no ever leaves the key storage. */
export async function loadKeyStatus(): Promise<KeyStatus> {
  let status = await invoke<Record<string, boolean>>('get_api_key_status');
  if (isAndroid) {
    try {
      const durable = await invoke<Record<string, boolean>>('plugin:verenu-security|getCredentialStatus');
      status = { ...status, ...durable };
    } catch (err) {
      console.warn('native credential status unavailable:', err);
    }
  }
  return { ...status, local: true } as KeyStatus;
}

/** Checks a pasted key with its service, then saves it. A key that could not be checked is still saved. */
export async function saveProviderKey(provider: BuiltinProviderId, raw: string): Promise<{ error?: string; notice?: string }> {
  const key = raw.trim();
  if (!key) return { error: 'Paste your key first.' };
  let validation: { status: 'valid' | 'invalid' | 'unknown'; message: string };
  try {
    validation = await invoke<typeof validation>('validate_api_key', { provider, key });
  } catch (err) {
    validation = { status: 'unknown', message: formatIpcError(err, 'Could not verify this API key') };
  }
  if (validation.status === 'invalid') return { error: validation.message || 'The service did not accept this key.' };

  try {
    if (isAndroid) {
      try {
        await invoke('plugin:verenu-security|saveCredential', { provider, key });
      } catch (error) {
        console.warn('direct Android credential save unavailable; using bridge fallback', error);
      }
    }
    await invoke('save_api_key', { provider, key });
    if (isAndroid) await invoke('android_keystore_save', { provider, key });
    if (!(await loadKeyStatus())[provider]) {
      return { error: 'Verenu could not confirm that this key was saved. Unlock your system key storage and try again.' };
    }
    window.dispatchEvent(new CustomEvent('verenu:api-key-saved', { detail: { provider } }));
    void refreshCatalog(provider, []);
    return validation.status === 'valid'
      ? { notice: 'Key checked and saved.' }
      : { notice: 'Key saved, but it could not be checked. Try a dictation to be sure.' };
  } catch (e) {
    console.error('save_api_key failed', e);
    return { error: formatIpcError(e, 'Could not save this API key on this device') };
  }
}

/** Throws when the key could not be removed. */
export async function removeProviderKey(provider: BuiltinProviderId): Promise<void> {
  if (isAndroid) {
    try {
      await invoke('plugin:verenu-security|saveCredential', { provider, key: '' });
    } catch (err) {
      console.warn('direct Android credential delete unavailable; using bridge fallback', err);
    }
  }
  await invoke('delete_api_key', { provider });
  if (isAndroid) await invoke('android_keystore_save', { provider, key: '' });
  window.dispatchEvent(new CustomEvent('verenu:api-key-deleted', { detail: { provider } }));
}
