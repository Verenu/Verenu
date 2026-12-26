<script lang="ts">
	import { appStore } from '../../stores';
	import { preloadPage } from '../../navigation.svelte';
	import { insightsSession } from '../../views/insights/session.svelte';
	import Icon from '../Icon.svelte';

	const BASE = [
		{ id: 'home', label: 'Home', icon: 'home' },
		{ id: 'insights', label: 'Insights', icon: 'chart' },
	] as const;

	const LIBRARY = [{ id: 'contexts', label: 'Contexts', icon: 'layers' }] as const;
	const LEGACY_LIBRARY = [
		{ id: 'dictionary', label: 'Words', icon: 'book' },
		{ id: 'snippets', label: 'Snippets', icon: 'scissors' },
	] as const;
	const TAIL = [{ id: 'style', label: 'Style', icon: 'pencil' }] as const;

	const items = $derived([
		...BASE,
		...(appStore.legacyFeaturesEnabled ? LEGACY_LIBRARY : LIBRARY),
		...TAIL,
	]);

	function openSettings() {
		appStore.settingsMobileList = true;
		appStore.settingsOpen = true;
	}

	function go(page: (typeof items)[number]['id']) {
		appStore.settingsOpen = false;
		appStore.settingsMobileList = false;
		if (page === 'insights') insightsSession.tab = null;
		appStore.currentPage = page;
	}
</script>

<nav class="mobile-nav" aria-label="Primary">
	{#each items as item (item.id)}
		{@const active = appStore.currentPage === item.id && !appStore.settingsOpen}
		<button
			class="mobile-nav-item"
			class:active
			aria-current={active ? 'page' : undefined}
			onpointerdown={() => preloadPage(item.id)}
			onclick={() => go(item.id)}
		>
			<span class="mobile-nav-icon" aria-hidden="true">
				<Icon name={item.icon} size={22} stroke={active ? 2.1 : 1.75} />
			</span>
			<span class="mobile-nav-label">{item.label}</span>
		</button>
	{/each}
	<button
		class="mobile-nav-item"
		class:active={appStore.settingsOpen}
		aria-current={appStore.settingsOpen ? 'page' : undefined}
		onclick={openSettings}
	>
		<span class="mobile-nav-icon" aria-hidden="true">
			<Icon name="settings" size={22} stroke={appStore.settingsOpen ? 2.1 : 1.75} />
		</span>
		<span class="mobile-nav-label">Settings</span>
	</button>
</nav>

<style>
	.mobile-nav {
		display: flex;
		gap: 4px;
		height: calc(68px + var(--safe-bottom, 0px));
		padding: 8px 8px calc(8px + var(--safe-bottom, 0px));
		padding-left: calc(8px + env(safe-area-inset-left, 0px));
		padding-right: calc(8px + env(safe-area-inset-right, 0px));
		background: var(--sidebar-bg);
		border-top: 1px solid var(--line);
		position: sticky;
		bottom: 0;
		z-index: 70;
	}

	.mobile-nav-item {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 4px;
		padding: 0;
		background: transparent;
		border: 0;
		color: var(--ink-mute);
		font-size: var(--fs-caption);
		font-weight: 500;
		-webkit-tap-highlight-color: transparent;
	}

	.mobile-nav-icon {
		display: flex;
		align-items: center;
		justify-content: center;
		position: relative;
		width: 56px;
		height: 30px;
		border-radius: 999px;
	}

	.mobile-nav-icon::before {
		content: '';
		position: absolute;
		inset: 0;
		border-radius: 999px;
		background: var(--control-active);
		opacity: 0;
		transform: scaleX(0.6);
		transition: transform var(--ui-duration-base) var(--ui-ease-out), opacity var(--ui-duration-fast) var(--ui-ease-out);
	}

	.mobile-nav-icon :global(svg) { position: relative; }

	.mobile-nav-item:active .mobile-nav-icon::before {
		opacity: 1;
		transform: scaleX(0.8);
		background: var(--control-hover);
	}

	.mobile-nav-label {
		line-height: 1;
		max-width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.mobile-nav-item.active {
		color: var(--ink);
		font-weight: 600;
	}

	.mobile-nav-item.active .mobile-nav-icon::before {
		opacity: 1;
		transform: scaleX(1);
		background: var(--control-active);
	}

	@media (prefers-reduced-motion: reduce) {
		.mobile-nav-icon::before { transition: none; }
	}
</style>
