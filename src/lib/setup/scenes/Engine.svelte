<script lang="ts">
  import { computerWord } from '../words';
  import { localSttStore } from '../../localSttStore.svelte';
  import { nextDownload, sizeLabel } from '../speechPlan';
  import type { SetupFlow } from '../setupFlow.svelte';
  import LanguagePick from './LanguagePick.svelte';

  let { flow, onnext, onkey }: { flow: SetupFlow; onnext: () => void; onkey: () => void } = $props();

  const plan = $derived(flow.plan);
  const next = $derived(plan ? nextDownload(plan, localSttStore.models) : null);
  /** The better model that follows by itself once the first one works. */
  const later = $derived(plan?.starter && next?.id === plan.starter.id ? plan.main : null);
  const keepSaved = $derived(flow.engine === 'saved' && flow.engineReady);

  function useDevice() {
    flow.chooseDevice();
    onnext();
  }
</script>

{#if keepSaved}
  <h1 tabindex="-1">Your speech model is ready.</h1>
  <div>
    <p>Keep the one you use now, or pick another.</p>
    <div class="acts">
      <button class="btn-primary main" data-primary onclick={onnext}>Keep it</button>
      {#if plan}<button class="btn-quiet main" onclick={useDevice}>{next ? `Download the free model, ${sizeLabel(next.sizeMb)}` : 'Use the on-device model'}</button>{/if}
      <button class="btn-quiet main" onclick={onkey}>Use an API key</button>
    </div>
    <LanguagePick {flow} />
  </div>
{:else if plan === null}
  <h1 tabindex="-1">{flow.unsupportedLanguage ? `${flow.unsupportedLanguage} needs a cloud service.` : 'Verenu needs a key to hear you.'}</h1>
  <div>
    <p>{flow.unsupportedLanguage
      ? `No speech model on this ${computerWord} understands it. A cloud service does, and Groq gives you a key for free. You can also pick another language.`
      : flow.localSupported === false || !flow.localUnsupportedReason
      ? `This ${computerWord} can't turn your voice into words by itself, so a speech service does it. A key is like a password for that service. Groq gives you one for free.`
      : flow.localUnsupportedReason}</p>
    <div class="acts"><button class="btn-primary main" data-primary onclick={onkey}>{flow.unsupportedLanguage ? 'Use an API key' : 'Continue'}</button></div>
    <LanguagePick {flow} />
  </div>
{:else}
  <h1 tabindex="-1">Verenu needs a speech model.</h1>
  <div>
    <div class="way">
      <h2>In the cloud <span class="ui-badge ui-badge--voice">Recommended</span></h2>
      <p>The fastest and most accurate, with the best clean-up. It needs an API key, and Groq gives you one for free.</p>
      <div class="acts"><button class="btn-primary main" data-primary onclick={onkey}>Use an API key</button></div>
    </div>
    <div class="way">
      <h2>On this {computerWord}</h2>
      <p>Free, no account, and what you say stays here. Less accurate{flow.cleanupOffer ? '. AI clean-up is a download of its own' : ', with simpler clean-up'}.</p>
      <div class="acts">
        <button class="btn-ghost main" disabled={!plan} onclick={useDevice}>
          {!plan ? 'One moment' : next ? `Download, ${sizeLabel(next.sizeMb)}` : 'Continue'}
        </button>
      </div>
      {#if later}<p class="note">A more accurate one ({sizeLabel(later.sizeMb)}) follows in the background.</p>{/if}
    </div>
    <LanguagePick {flow} />
  </div>
{/if}

<style>
  .way + .way { margin-top: 20px; padding-top: 20px; border-top: 1px solid var(--line); }
  h2 { display: flex; align-items: center; gap: 10px; margin: 0 0 4px; color: var(--ink); font-size: 18px; font-weight: 600; line-height: 1.4; }
  .way p { font-size: 15.5px; }
  .way .acts { margin-top: 14px; }
  @media (max-height: 699px) {
    .way + .way { margin-top: 14px; padding-top: 14px; }
    .way p { font-size: 14.5px; line-height: 1.4; }
    .way .acts, .way .note { margin-top: 10px; }
  }
  @media (max-height: 599px) { .way .note { display: none; } }
</style>
