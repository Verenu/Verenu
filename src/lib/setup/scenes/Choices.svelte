<script lang="ts">
  import Callout from '../../components/Callout.svelte';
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
  import { localSttStore } from '../../localSttStore.svelte';
  import { transcriptionLanguages, type TranscriptionLanguageCode } from '../../transcriptionLanguages';
  import { cleanupCards, toneCards } from '../setupData';
  import { nextDownload, sizeLabel } from '../speechPlan';
  import CleanupModel from './CleanupModel.svelte';
  import RuleText from './RuleText.svelte';
  import { chordNames, computerWord } from '../words';
  import type { SetupFlow } from '../setupFlow.svelte';

  /** The first settings, asked once dictation has already worked. Every row has a sensible answer picked. */
  let { flow, onnext, onkey }: { flow: SetupFlow; onnext: () => void; onkey: () => void } = $props();

  const levels = $derived([
    { value: 'none' as CleanupIntensity, label: 'Off' },
    ...(!flow.canRewrite || flow.cleanupLevel === 'rules' ? [{ value: 'rules' as CleanupIntensity, label: 'Basic' }] : []),
    // A level that came from another device stays in view, even while nothing here can do it.
    ...cleanupCards.filter((card) => card.id !== 'none' && (flow.canRewrite || card.id === flow.cleanupLevel)).map((card) => ({ value: card.id, label: card.name })),
  ]);
  const DETAIL: Record<CleanupIntensity, string> = $derived({
    none: 'Exactly what you said.',
    rules: flow.language === 'en' ? 'Drops the "um"s and fixes spacing. No AI.' : 'Only works in English so far.',
    light: 'Fixes slips, not wording.',
    medium: 'Smoother, nothing left out.',
    high: 'Short and clear.',
  });
  const rewrites = $derived(flow.canRewrite && !['none', 'rules'].includes(flow.cleanupLevel));
  const looks: { value: AppearanceMode; label: string }[] = [
    { value: 'system', label: 'System' }, { value: 'light', label: 'Light' }, { value: 'dark', label: 'Dark' },
  ];
  const languages = [...transcriptionLanguages]
    .sort((a, b) => a.label.localeCompare(b.label))
    .map((language) => ({ value: language.code as TranscriptionLanguageCode, label: language.label }));
  const spoken = $derived(languages.find((language) => language.value === flow.language)?.label ?? '');
  /** Everything the chosen language still has to download, the starter included. */
  const missing = $derived.by(() => {
    const plan = flow.plan;
    const first = plan && nextDownload(plan, localSttStore.models);
    return first ? sizeLabel(first.sizeMb + (first.id === plan.main.id ? 0 : plan.main.sizeMb)) : '';
  });
  const arriving = $derived(flow.engine === 'device' && !flow.engineReady && flow.downloading && !flow.failedDownload);
  const noShortcut = $derived(desktopShortcut('dictation')?.active === null);
</script>

<h1 tabindex="-1">Make it yours.</h1>
<p class="aside">Everything here can change later, in Settings.</p>
<div class="choices" data-testid="setup-choices">
  {#if flow.engine === 'device' && flow.appleStatus?.available}
    <Row label="Apple Intelligence" description="Rewrites on this Mac. Free, no key.">
      <Toggle checked={flow.appleCleanup} label="Use Apple Intelligence" onchange={(value) => { flow.appleCleanup = value; if (flow.cleanup !== 'none') flow.cleanup = null; }} />
    </Row>
  {:else if flow.wantsLocalCleanup && flow.cleanupOffer !== undefined && !flow.deviceBlocked}
    <CleanupModel {flow} />
  {/if}
  <Row label="Writing" description={DETAIL[flow.cleanupLevel]}>
    <Segmented value={flow.cleanupLevel} options={levels} label="Writing" onchange={(value) => (flow.cleanup = value)} />
    {#snippet below()}
      {#if flow.cleanupLevel !== 'none' && flow.cleanupLevel !== 'rules'}<RuleText level={flow.cleanupLevel} />{/if}
      {#if !flow.canRewrite && !flow.wantsLocalCleanup}<button class="ui-link more" onclick={() => openSetupSettings('models')}>Add AI that rewrites sentences</button>{/if}
    {/snippet}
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
  <Row label="You speak" description={arriving ? 'Its speech model is downloading. You can carry on.' : ''}>
    <CompactSelect value={flow.language} options={languages} label="Language you speak" onchange={(value) => (flow.language = value)} />
    {#snippet below()}
      {#if flow.deviceBlocked}
        <Callout compact data-testid="language-blocked" action={{ label: 'Use a cloud service', onclick: onkey }}>
          No speech model on this {computerWord} understands {spoken}. Pick another language, or use a cloud service.
        </Callout>
      {:else if flow.needsDownloadApproval}
        <Callout severity="info" compact data-testid="language-download" action={{ label: `Download, ${missing}`, onclick: () => flow.approveDownload() }}>
          {spoken} needs another speech model.
        </Callout>
      {:else if flow.engine === 'device' && !flow.engineReady && flow.failedDownload}
        <Callout compact action={{ label: 'Try again', onclick: () => flow.retryDownload() }}>The download stopped.</Callout>
      {/if}
    {/snippet}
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
    <button class="btn-primary main" data-primary disabled={flow.finishing || flow.deviceBlocked || flow.needsDownloadApproval} onclick={onnext}>Continue</button>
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
  .choices :global(.ui-row-below .callout) { margin-top: 6px; }
  .choices .more { font-size: 13px; }
  /* The way on stays in reach while the choices scroll behind it. */
  .finish { position: sticky; z-index: 1; bottom: calc(-24px - var(--safe-bottom, 0px)); margin-top: 0; padding-block: 10px 24px; background: var(--paper); }
</style>
