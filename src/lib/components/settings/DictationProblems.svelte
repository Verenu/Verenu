<script lang="ts">
  import type { DictationProblem } from '../../dictationHealth';
  import { currentProblems, dictationHealth } from '../../dictationHealthStore.svelte';
  import { localLlmStore } from '../../localLlmStore.svelte';
  import { localSttStore } from '../../localSttStore.svelte';
  import { unfold } from '../../motion';
  import { phone } from '../../phone/phone.svelte';
  import { BUILTIN_PROVIDERS } from './builtinProviders';
  import { localModelDownloads } from './localModelDownloads';
  import { splitModelId } from './models';
  import ServiceConnect from './ServiceConnect.svelte';
  import { openService } from './serviceNavigation.svelte';

  /** What stops or weakens dictation right now, each with the one thing that fixes it. Renders nothing when all is well. */
  let { onconnected, onchoose, problems: given, connecting = $bindable(null) }: {
    onconnected?: (provider: string) => void;
    /** Used where the choices are already on this page. Elsewhere the button opens Models & providers. */
    onchoose?: () => void;
    /** From a page that knows more than the last check. */
    problems?: DictationProblem[];
    /** The service whose key is being typed here. */
    connecting?: string | null;
  } = $props();

  const problems = $derived(given ?? currentProblems());

  const builtin = (provider: string | null) => BUILTIN_PROVIDERS.find(entry => entry.id === provider);

  /** The chosen on-device models that are missing, so the fix downloads exactly those. */
  const missing = $derived.by(() => {
    const input = dictationHealth.input;
    if (!input) return [];
    return ([['transcription', input.transcriptionModel, localSttStore], ['cleanup', input.cleanupModel, localLlmStore]] as const).flatMap(([task, id, store]) => {
      const parsed = splitModelId(id);
      if (parsed?.provider !== 'local' || (task === 'cleanup' && !input.cleanupEnabled)) return [];
      const model = store.models.find(entry => entry.id === parsed.model);
      // Getting a cleanup model also gets the engine that runs it, so a missing engine has the same fix.
      const engineMissing = task === 'cleanup' && !input.cleanupEngineInstalled;
      return model && (!model.is_downloaded || engineMissing) ? [{ task, id: parsed.model, model, progress: store.downloadProgress[parsed.model]?.progress ?? null }] : [];
    });
  });
  const downloading = $derived(missing.some(entry => entry.model.is_downloading));
  const percent = $derived(Math.round(100 * missing.reduce((sum, entry) => sum + (entry.progress ?? 0), 0) / Math.max(1, missing.length)));

  function choose() {
    if (onchoose) onchoose();
    else openService(null);
  }

  function run(problem: DictationProblem) {
    const fix = problem.fix;
    if (!fix) return;
    if (fix.kind === 'download' && missing.length) {
      for (const entry of missing) void localModelDownloads[entry.task].download(entry.id);
    } else if (fix.kind === 'connect' && builtin(fix.provider)) connecting = fix.provider;
    else if (fix.kind === 'connect') openService(fix.provider);
    else choose();
  }
</script>

{#each problems as problem (problem.title)}
  <section class="problem" class:desktop={!phone.on} class:blocked={problem.level === 'blocked'} role={problem.level === 'blocked' ? 'alert' : 'status'} transition:unfold>
    <div class="line">
      <span class="ui-dot" class:ui-dot--bad={problem.level === 'blocked'} class:ui-dot--warn={problem.level === 'warning'} aria-hidden="true"></span>
      <div class="text">
        <p class="title">{problem.title}</p>
        <p class="detail">{problem.detail}</p>
      </div>
      {#if problem.fix && (!connecting || connecting !== problem.provider)}
        <div class="buttons">
          {#if problem.fix.kind === 'connect'}
            <button type="button" class="btn-ghost btn-compact" onclick={choose}>Use something else</button>
          {/if}
          <button type="button" class="{problem.level === 'blocked' ? 'btn-primary' : 'btn-ghost'} btn-compact" disabled={problem.fix.kind === 'download' && downloading} onclick={() => run(problem)}>
            {problem.fix.kind === 'download' && downloading ? `Downloading ${percent}%` : problem.fix.label}
          </button>
        </div>
      {/if}
    </div>
    {#if problem.fix?.kind === 'connect' && connecting === problem.provider}
      {@const provider = builtin(problem.provider)}
      {#if provider}
        <div class="inline" transition:unfold>
          <ServiceConnect
            {provider}
            autofocus
            replacing={dictationHealth.input?.keys[provider.id] === true}
            submitLabel="Check and save"
            oncancel={() => (connecting = null)}
            onconnect={() => () => { connecting = null; onconnected?.(provider.id); document.querySelector<HTMLElement>('.settings-page .settings-h')?.focus({ preventScroll: true }); }}
          />
        </div>
      {/if}
    {/if}
  </section>
{/each}

<style>
  .problem { margin: 0 0 var(--s-3); padding: 14px var(--s-4); border: 1px solid var(--line); border-radius: var(--r-md); background: var(--card); }
  .problem.blocked { border-color: color-mix(in srgb, var(--danger) 45%, var(--line)); }
  .line { display: flex; flex-wrap: wrap; align-items: center; gap: 10px var(--s-3); }
  .line > .ui-dot { align-self: flex-start; margin-top: 7px; }
  .text { flex: 1 1 min(260px, calc(100% - 20px)); min-width: 0; }
  .title { margin: 0; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 1.45; }
  .detail { margin: 1px 0 0; color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.5; text-wrap: pretty; }
  .buttons { display: flex; flex-wrap: wrap; gap: var(--s-2); }
  .inline { margin: var(--s-3) 0 2px; padding: var(--s-3) 0 0 20px; border-top: 1px solid var(--line-soft); }
  @container settings-panel (max-width: 520px) { .inline { padding-left: 0; } }
  /* Under the text there, so they start where it starts. */
  @container settings-panel (max-width: 560px) { .desktop .buttons { padding-left: 20px; } }
</style>
