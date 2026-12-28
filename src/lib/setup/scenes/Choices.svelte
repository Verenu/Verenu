<script lang="ts">
  import CompactSelect from '../../components/CompactSelect.svelte';
  import Keycaps from '../../components/Keycaps.svelte';
  import Row from '../../components/Row.svelte';
  import Segmented from '../../components/Segmented.svelte';
  import Toggle from '../../components/Toggle.svelte';
  import { modelLabel } from '../../components/settings/modelPresets';
  import { isAndroid, isWindows } from '../../platform';
  import type { AppearanceMode, CleanupIntensity, ToneId } from '../../settings';
  import { openSetupSettings } from '../../settingsNavigation';
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import { appStore } from '../../stores';
  import { transcriptionLanguages, type TranscriptionLanguageCode } from '../../transcriptionLanguages';
  import { cleanupCards, toneCards } from '../setupData';
  import { chordNames } from '../words';
  import type { SetupFlow } from '../setupFlow.svelte';

  /** The first settings, asked once dictation has already worked. Every row has a sensible answer picked. */
  let { flow, next, onnext }: { flow: SetupFlow; next: string; onnext: () => void } = $props();

  const levels = $derived([
    { value: 'none' as CleanupIntensity, label: 'Off' },
    ...(!flow.canRewrite || flow.cleanupLevel === 'rules' ? [{ value: 'rules' as CleanupIntensity, label: 'Basic' }] : []),
    ...(flow.canRewrite ? cleanupCards.filter((card) => card.id !== 'none').map((card) => ({ value: card.id, label: card.name })) : []),
  ]);
  const DETAIL: Record<CleanupIntensity, string> = {
    none: 'Exactly what you said.',
    rules: 'Drops the "um"s and fixes spacing.',
    light: 'Fixes slips, not wording.',
    medium: 'Smoother, nothing left out.',
    high: 'Short and clear.',
  };
  const rewrites = $derived(flow.canRewrite && !['none', 'rules'].includes(flow.cleanupLevel));
  const looks: { value: AppearanceMode; label: string }[] = [
    { value: 'system', label: 'System' }, { value: 'light', label: 'Light' }, { value: 'dark', label: 'Dark' },
  ];
  const languages = [...transcriptionLanguages]
    .sort((a, b) => a.label.localeCompare(b.label))
    .map((language) => ({ value: language.code as TranscriptionLanguageCode, label: language.label }));
  const noShortcut = $derived(desktopShortcut('dictation')?.active === null);
</script>

<h1 tabindex="-1">Make it yours.</h1>
<p class="aside">Everything here can change later, in Settings.</p>
<div class="choices" data-testid="setup-choices">
  {#if flow.engine === 'device' && flow.appleStatus?.available}
    <Row label="Apple Intelligence" description="Rewrites on this Mac. Free, no key.">
      <Toggle checked={flow.appleCleanup} label="Use Apple Intelligence" onchange={(value) => { flow.appleCleanup = value; if (flow.cleanup !== 'none') flow.cleanup = null; }} />
    </Row>
  {/if}
  <Row label="Writing" description={DETAIL[flow.cleanupLevel]}>
    <Segmented value={flow.cleanupLevel} options={levels} label="Writing" onchange={(value) => (flow.cleanup = value)} />
    {#snippet below()}{#if !flow.canRewrite}<button class="ui-link more" onclick={() => openSetupSettings('models')}>Add AI that rewrites sentences</button>{/if}{/snippet}
  </Row>
  {#if rewrites}
    <Row label="Tone">
      <Segmented value={flow.tone} options={toneCards.map((card) => ({ value: card.id as ToneId, label: card.name }))} label="Tone" onchange={(value) => (flow.tone = value)} />
    </Row>
  {/if}
  {#if !isAndroid}
    <Row label="You listen with" description={flow.usesHeadphones ? 'Other sound keeps playing.' : `Other sound is muted${isWindows ? ' and media paused' : ''} while you talk.`}>
      <Segmented value={flow.usesHeadphones ? 'headphones' : 'speakers'} options={[{ value: 'headphones', label: 'Headphones' }, { value: 'speakers', label: 'Speakers' }]} label="You listen with" onchange={(value) => (flow.usesHeadphones = value === 'headphones')} />
    </Row>
  {/if}
  <Row label="Theme">
    <Segmented value={appStore.appearanceMode} options={looks} label="Theme" onchange={(value) => flow.setLook(value)} />
  </Row>
  <Row label="You speak">
    <CompactSelect value={flow.language} options={languages} label="Language you speak" onchange={(value) => (flow.language = value)} />
  </Row>
  {#if !isAndroid}
    <Row label="Shortcut" description={noShortcut ? 'Your desktop has not turned it on yet.' : ''}>
      {#if !noShortcut}<Keycaps keys={chordNames()} />{/if}
      <button class="btn-ghost btn-compact" aria-label="Change the shortcut" onclick={() => openSetupSettings('general')}>{noShortcut ? 'Set it up' : 'Change'}</button>
    </Row>
  {/if}
  <Row label="Speech model" description={flow.speechModel ? modelLabel(flow.speechModel).replace(/^Local: /, 'On this device: ') : ''}>
    <button class="btn-ghost btn-compact" aria-label="Change the speech model" onclick={() => openSetupSettings('models')}>Change</button>
  </Row>
  <div class="acts finish">
    <button class="btn-primary main" data-primary disabled={flow.finishing} onclick={onnext}>{next}</button>
  </div>
  {#if flow.saveError}
    <p class="note bad" role="alert">{flow.saveError} {#if flow.conflict}<button class="ui-link" onclick={() => location.reload()}>Reload setup</button>{/if}</p>
  {/if}
</div>

<style>
  .aside { grid-column: 1; }
  .choices { container-type: inline-size; min-width: 0; grid-column: 2; grid-row: 1 / span 2; }
  @media (max-width: 759px) { .choices { grid-column: 1; grid-row: auto; } }
  .choices :global(.ui-row) { padding-inline: 0; }
  .choices :global(.ui-row::before) { left: 0; }
  .choices :global(.ui-row-control) { display: flex; align-items: center; gap: 10px; }
  /* A wide choice goes below its label when there is no room beside it. */
  @container (max-width: 430px) {
    .choices :global(.ui-row:has([aria-label='Writing'] > :nth-of-type(4))) { grid-template-columns: minmax(0, 1fr); gap: 8px; }
    .choices :global([aria-label='Writing']:has(> :nth-of-type(4))) { width: 100%; }
  }
  @container (max-width: 380px) {
    .choices :global(.ui-row:has([aria-label='Tone'])) { grid-template-columns: minmax(0, 1fr); gap: 8px; }
    .choices :global([aria-label='Tone']) { width: 100%; }
  }
  .choices .more { font-size: 13px; }
  /* The way on stays in reach while the choices scroll behind it. */
  .finish { position: sticky; z-index: 1; bottom: calc(-24px - var(--safe-bottom, 0px)); margin-top: 0; padding-block: 10px 24px; background: var(--paper); }
</style>
