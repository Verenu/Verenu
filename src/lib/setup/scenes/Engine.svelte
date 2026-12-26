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
  <h1 tabindex="-1">Verenu needs a key to hear you.</h1>
  <div>
    <p>{flow.localSupported === false || !flow.localUnsupportedReason
      ? `This ${computerWord} can't turn your voice into words by itself, so a speech service does it. A key is like a password for that service. Groq gives you one for free.`
      : flow.localUnsupportedReason}</p>
    <div class="acts"><button class="btn-primary main" data-primary onclick={onkey}>Continue</button></div>
    <LanguagePick {flow} />
  </div>
{:else}
  <h1 tabindex="-1">Verenu needs a speech model.</h1>
  <div>
    <p>It turns your voice into words. Free, no account, and what you say stays on this {computerWord}.</p>
    <div class="acts">
      <button class="btn-primary main" data-primary disabled={!plan} onclick={useDevice}>
        {!plan ? 'One moment' : next ? `Download, ${sizeLabel(next.sizeMb)}` : 'Continue'}
      </button>
      <button class="btn-quiet main" onclick={onkey}>Use my own API key</button>
    </div>
    {#if later}<p class="note">A more accurate one ({sizeLabel(later.sizeMb)}) follows in the background.</p>{/if}
    <LanguagePick {flow} />
  </div>
{/if}
