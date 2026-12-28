<script lang="ts">
	import { onMount } from 'svelte';
	import { invoke, listen } from '../tauri';
	import { isAndroid } from '../platform';
	import {
		ANDROID_PERMISSION_ORDER,
		FALLBACK_RATIONALE,
		missingRequired,
		parseGrant,
		recoveryCopy,
		type AndroidPermissionId,
		type AndroidPermissionSnapshot,
		type PermissionGrant,
	} from '../android/permissions';

	let snapshot = $state<AndroidPermissionSnapshot>({
		microphone: 'not_asked',
		accessibility_service: 'not_asked',
		battery_exemption: 'not_asked',
		notifications: 'not_asked',
	});
	let rationale = $state<Record<AndroidPermissionId, string>>({ ...FALLBACK_RATIONALE });
	let requesting = $state<AndroidPermissionId | null>(null);
	let note = $state('');

	const missing = $derived(missingRequired(snapshot));

	async function refresh() {
		note = '';
		try {
			const entries = await invoke<Array<{ id: string; rationale: string }>>(
				'android_permission_rationale',
			);
			for (const entry of entries) {
				const id = entry.id as AndroidPermissionId;
				if (id in rationale && entry.rationale) rationale[id] = entry.rationale;
			}
		} catch {
		}
		try {
			const nativeSnapshot = await invoke<Partial<Record<AndroidPermissionId, string>>>(
				'android_read_permissions',
			);
			updateSnapshot(nativeSnapshot);
		} catch {
		}
	}

	async function request(permission: AndroidPermissionId) {
		if (requesting) return;
		requesting = permission;
		note = '';
		try {
			await invoke('android_request_permission', { permission });
		} catch {
			note = 'Could not open the system prompt. Use the Settings shortcut below instead.';
		} finally {
			requesting = null;
		}
	}

	function updateSnapshot(payload: Partial<Record<AndroidPermissionId, string>>) {
		for (const id of ANDROID_PERMISSION_ORDER) {
			const raw = payload[id];
			if (typeof raw === 'string') snapshot[id] = parseGrant(raw);
		}
	}

	function applySnapshot(payload: Partial<Record<AndroidPermissionId, string>>) {
		updateSnapshot(payload);
		void refresh();
	}

	onMount(() => {
		let disposed = false;
		const unlisteners: Array<() => void> = [];
		void refresh();
		if (import.meta.env.DEV && !(globalThis as typeof globalThis & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__) {
			simulateGranted();
		}
		const refreshOnReturn = () => {
			if (document.visibilityState === 'visible') void refresh();
		};
		window.addEventListener('focus', refreshOnReturn);
		document.addEventListener('visibilitychange', refreshOnReturn);
		Promise.all([
			listen<Partial<Record<AndroidPermissionId, string>>>(
				'verenu:android-permission-snapshot',
				(event) => {
					if (!disposed) applySnapshot(event.payload ?? {});
				},
			),
			listen<{ permission: string }>('verenu:android-permission-revoked', (event) => {
				const id = event.payload?.permission as AndroidPermissionId | undefined;
				if (!disposed && id && id in snapshot) {
					snapshot[id] = 'denied' as PermissionGrant;
					void refresh();
				}
			}),
		])
			.then((stops) => {
				if (disposed) stops.forEach((stop) => stop());
				else unlisteners.push(...stops);
			})
			.catch(() => {});
		return () => {
			disposed = true;
			window.removeEventListener('focus', refreshOnReturn);
			document.removeEventListener('visibilitychange', refreshOnReturn);
			unlisteners.forEach((stop) => stop());
		};
	});

	function simulateGranted() {
		snapshot = {
			microphone: 'granted',
			accessibility_service: 'granted',
			battery_exemption: 'granted',
			notifications: 'granted',
		};
		void refresh();
	}

	function permissionLabel(id: AndroidPermissionId): string {
		switch (id) {
			case 'microphone':
				return 'Microphone';
			case 'accessibility_service':
				return 'Accessibility service';
			case 'battery_exemption':
				return 'Battery optimization';
			case 'notifications':
				return 'Notifications';
		}
	}

	function actionLabel(id: AndroidPermissionId, grant: PermissionGrant): string {
		if (id === 'accessibility_service' || id === 'battery_exemption') return 'Open Settings';
		if (grant === 'permanently_denied') return 'Open Settings';
		return 'Allow';
	}
</script>

<div class="android-perms">
	{#if !isAndroid}
		<p class="preview-note" role="note">
			Android permission preview. On a device, each row opens its Android prompt or Settings page.
			<button class="btn-ghost btn-compact ui-focus-ring" onclick={simulateGranted}>
				Simulate granted
			</button>
		</p>
	{/if}

	<ol class="perm-list">
		{#each ANDROID_PERMISSION_ORDER as id (id)}
			{@const grant = snapshot[id]}
			<li class="perm-row">
				<span class="perm-name" title={rationale[id]}>{permissionLabel(id)}</span>
				{#if grant === 'granted'}
					<span class="perm-state">On</span>
				{:else}
					<button class="btn-ghost btn-compact ui-focus-ring" aria-describedby="perm-why-{id}" disabled={requesting === id} onclick={() => request(id)}>
						{requesting === id ? 'Opening…' : actionLabel(id, grant)}
					</button>
					<p class="perm-why" id="perm-why-{id}">{recoveryCopy(id, grant)}</p>
				{/if}
			</li>
		{/each}
	</ol>

	{#if note}<p class="perm-note" role="status">{note}</p>{/if}
	{#if missing.length > 0}
		<p class="perm-blocked" role="status">
			Dictation needs {missing.length === 2 ? 'microphone and accessibility access' : missing[0] === 'microphone' ? 'microphone access' : 'the accessibility service'}.
		</p>
	{/if}
</div>

<style>
	.android-perms { display: grid; gap: 12px; width: 100%; }
	.preview-note { display: flex; align-items: center; justify-content: space-between; gap: 10px; margin: 0; color: var(--ink-mute); font-size: var(--fs-small); }
	.perm-list { margin: 0; padding: 0; list-style: none; }
	.perm-row { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 2px var(--s-4); min-height: 52px; padding: var(--s-2) 0; }
	.perm-row + .perm-row { border-top: 1px solid var(--line-soft); }
	.perm-name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
	.perm-state { color: var(--ink-mute); font-size: var(--fs-body); }
	.perm-why { grid-column: 1 / -1; margin: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; }
	.perm-note, .perm-blocked { margin: 0; font-size: var(--fs-small); }
	.perm-blocked { color: var(--warning); }
</style>
