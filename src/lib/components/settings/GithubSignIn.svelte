<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from '../Icon.svelte';
  import { formatIpcError } from '../../errors';
  import { GITHUB_DEVICE_PAGE, closeGithubSignIn, githubState, startGithubSignIn } from '../../githubStore.svelte';
  import { openExternal } from '../../openExternal';
  import { phone } from '../../phone/phone.svelte';

  /** What signing in means, then the code. Closing it in any way stops the sign-in. `oncancel`
      closes the whole form, which the button in the row's header does too, except on phones. */
  let { onback, oncancel, ondone }: { onback?: () => void; oncancel: () => void; ondone: () => void } = $props();

  let starting = $state(false);
  let error = $state('');
  let copied = $state('');
  let alive = true;
  let started = false;
  let start = $state<HTMLButtonElement | null>(null);
  let open = $state<HTMLButtonElement | null>(null);

  const code = $derived(githubState.signIn.code);

  onMount(() => {
    alive = true;
    start?.focus();
    return () => {
      alive = false;
      if (starting || githubState.signIn.code) void closeGithubSignIn().catch(() => {});
    };
  });

  // The code goes away because somebody signed in, or because it did not work.
  $effect(() => {
    if (code) { started = true; return; }
    if (!started) return;
    started = false;
    if (githubState.signIn.signedIn) ondone();
    else void tick().then(() => start?.focus());
  });

  async function begin() {
    starting = true;
    error = copied = '';
    try {
      await startGithubSignIn();
      if (!alive) { await closeGithubSignIn(); return; }
      await tick();
      open?.focus();
    } catch (err) { if (alive) error = formatIpcError(err, 'Could not start signing in with GitHub.'); }
    finally { starting = false; }
  }

  async function leave(go: () => void) {
    started = false;
    go();
    await closeGithubSignIn().catch(() => {});
  }

  async function copy() {
    try { await navigator.clipboard.writeText(code ?? ''); copied = 'Code copied.'; }
    catch { copied = 'Could not copy. Type the code instead.'; }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="int-form sign-in" role="group" aria-label="Sign in with GitHub" onkeydown={(event) => { if (event.key === 'Escape') { event.preventDefault(); void leave(oncancel); } }}>
  {#if code}
    <p class="lead" id="github-code-label">Enter this code at GitHub</p>
    <div class="code" role="group" aria-labelledby="github-code-label"><span aria-hidden="true">{code}</span><span class="sr-only">{code.split('').join(' ')}</span></div>
    <div class="buttons">
      <button bind:this={open} type="button" class="btn-primary" onclick={() => void openExternal(GITHUB_DEVICE_PAGE)}><Icon name="external" />Open GitHub</button>
      <button type="button" class="btn-ghost" onclick={() => void copy()}><Icon name="copy" />Copy code</button>
      {#if phone.on}<button type="button" class="btn-ghost" onclick={() => void leave(oncancel)}>Cancel</button>{/if}
    </div>
    <p class="int-help"><strong>Only enter a code that Verenu shows you right now.</strong> Never enter one that somebody sent you.</p>
    <p class="int-help">Verenu only asks to read profile information. If GitHub asks for more, cancel there.</p>
    <p class="int-help" role="status">{copied ? `${copied} ` : ''}Waiting for you to enter the code.</p>
  {:else}
    <p class="lead">Count private contributions too</p>
    <dl class="int-facts">
      <dt>Verenu can</dt><dd>Read your profile information. This includes how many private repositories you have and whether two-factor authentication is on.</dd>
      <dt>It cannot</dt><dd>See your code or change anything.</dd>
      <dt>Shared</dt><dd>Your paired devices get your GitHub username. The sign-in and your private counts stay here, so private work only shows on devices where you sign in.</dd>
    </dl>
    <p class="int-help">If your GitHub profile already shows private contributions, your username is enough.</p>
    <div class="buttons">
      <button bind:this={start} type="button" class="btn-primary" disabled={starting} onclick={() => void begin()}>{starting ? 'Getting a code…' : 'Get a code'}</button>
      {#if onback}<button type="button" class="btn-ghost" onclick={() => void leave(onback)}>Back</button>
      {:else if phone.on}<button type="button" class="btn-ghost" onclick={() => void leave(oncancel)}>Cancel</button>{/if}
    </div>
    {#if error}<p class="int-error" role="alert">{error}</p>{/if}
  {/if}
</div>

<style>
  .lead { color: var(--ink-strong); font-size: 13px; font-weight: 500; line-height: 1.5; margin: 0 0 6px; }
  .code { background: var(--paper-2); border: 1px solid var(--line); border-radius: var(--r-sm); color: var(--ink-strong); font-family: var(--mono); font-size: clamp(26px, 9vw, 34px); font-weight: 600; letter-spacing: 0.06em; line-height: 1.2; padding: 14px 12px; text-align: center; user-select: text; }
  .code span { user-select: text; }
  .buttons { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 12px; }
  .int-help strong { color: var(--ink-strong); font-weight: 600; }
  /* The main button takes a row of its own, and the others share the next one. */
  :global(:root[data-phone]) .buttons > :global(*) { flex: 1 1 0; }
  :global(:root[data-phone]) .buttons > .btn-primary { flex-basis: 100%; }
</style>
