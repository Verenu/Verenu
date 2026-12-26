<script lang="ts">
  import CompactSelect from '../../components/CompactSelect.svelte';
  import Dialog from '../../components/Dialog.svelte';
  import Row from '../../components/Row.svelte';
  import Segmented from '../../components/Segmented.svelte';
  import Toggle from '../../components/Toggle.svelte';
  import type { CleanupIntensity, ToneId } from '../../settings';
  import { isAndroid, isWindows } from '../../platform';
  import { cleanupCards, toneCards, writingStylePreview } from '../setupData';
  import { splitModelId } from '../../components/settings/models';
  import type { SetupFlow } from '../setupFlow.svelte';

  /** Choices most people never need during setup. The defaults work, so nothing here is asked. */
  let { flow, onclose }: { flow: SetupFlow; onclose: () => void } = $props();

  const apple = $derived(flow.appleStatus?.available === true);
  /** Rewriting needs a language model. On-device speech alone brings none. */
  const canRewrite = $derived(flow.engine !== 'device' || flow.appleCleanup);
  const levels = $derived([
    { value: 'none' as CleanupIntensity, label: 'Off' },
    ...(!canRewrite || flow.cleanupLevel === 'rules' ? [{ value: 'rules' as CleanupIntensity, label: 'Basic' }] : []),
    ...(canRewrite ? cleanupCards.filter((card) => card.id !== 'none').map((card) => ({ value: card.id, label: card.name })) : []),
  ]);
  const detail = $derived(flow.cleanupLevel === 'rules'
    ? 'Removes filler sounds and fixes spacing. Keeps your wording.'
    : cleanupCards.find((card) => card.id === flow.cleanupLevel)?.desc ?? '');
  const rewrites = $derived(canRewrite && !['none', 'rules'].includes(flow.cleanupLevel));
  const preview = $derived(writingStylePreview(flow.cleanupLevel, flow.tone));
  const provider = $derived(splitModelId(flow.speechModel ?? '')?.provider);
</script>

<Dialog layer={110} title="Writing style" width={520} {onclose}>
  <div class="rows">
    {#if apple && flow.engine === 'device'}
      <Row label="Use Apple Intelligence" description="Rewrites on this Mac. Free, no key.">
        <Toggle checked={flow.appleCleanup} label="Use Apple Intelligence" onchange={(value) => { flow.appleCleanup = value; if (flow.cleanup !== 'none') flow.cleanup = null; }} />
      </Row>
    {/if}
    <Row label="Cleanup" description={detail}>
      <CompactSelect value={flow.cleanupLevel} options={levels} label="Cleanup" onchange={(value) => (flow.cleanup = value)} />
    </Row>
    {#if rewrites}
      <Row label="Tone">
        <Segmented value={flow.tone} options={toneCards.map((card) => ({ value: card.id as ToneId, label: card.name }))} label="Tone" onchange={(value) => (flow.tone = value)} />
      </Row>
    {/if}
    {#if !isAndroid}
      <Row label="Sound plays through" description={flow.usesHeadphones ? 'Your audio is left alone.' : `Verenu mutes other sound${isWindows ? ' and pauses media' : ''} while you talk.`}>
        <Segmented value={flow.usesHeadphones ? 'headphones' : 'speakers'} options={[{ value: 'headphones', label: 'Headphones' }, { value: 'speakers', label: 'Speakers' }]} label="Sound plays through" onchange={(value) => (flow.usesHeadphones = value === 'headphones')} />
      </Row>
    {/if}
  </div>
  <div class="preview" aria-live="polite">
    <p>"{preview.before}"</p>
    <p class="after">"{preview.after}"</p>
  </div>
  <p class="more">{provider === 'local' && !canRewrite ? 'To have it rewrite sentences too, add a cleanup model in Settings.' : 'You can change all of this later, for each app, in Settings.'}</p>
  {#snippet footer()}<button class="btn-primary" onclick={onclose}>Done</button>{/snippet}
</Dialog>

<style>
  .rows { margin: 0 calc(var(--s-4) * -1); }
  .preview { display: grid; gap: 6px; margin-top: 12px; padding: 14px 16px; border-radius: var(--r-md); background: var(--paper-2); font-size: 14px; line-height: 1.45; }
  p { margin: 0; color: var(--ink-mute); }
  .after { color: var(--ink); font-weight: 500; }
  .more { margin-top: 14px; font-size: 13px; }
</style>
