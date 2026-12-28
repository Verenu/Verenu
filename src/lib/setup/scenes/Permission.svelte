<script lang="ts">
  import { isAndroid, isMac } from '../../platform';
  import { computerWord } from '../words';
  import type { SetupPermissions } from '../setupPermissions.svelte';

  /** One permission at a time, asked for right when it is needed. */
  let { permissions, kind, onlater, onnext }: { permissions: SetupPermissions; kind: 'microphone' | 'typing'; onlater?: () => void; onnext?: () => void } = $props();

  const main = $derived(permissions.items.find((item) => (kind === 'microphone') === (item.id === 'microphone') && item.required));
  const extras = $derived(kind === 'typing' ? permissions.items.filter((item) => !item.required) : []);
  const allowed = $derived(kind === 'typing' && main?.state === 'granted');
  const waiting = $derived(!!main && permissions.busy === main.id);
  const stuck = $derived(kind === 'typing' && isMac && permissions.askedAccessibility && main?.state !== 'granted');
  const where = isAndroid ? "your phone's settings" : 'System Settings, under Privacy & Security';
</script>

{#if kind === 'microphone'}
  <h1 tabindex="-1">Let Verenu hear you.</h1>
  <div>
    {#if main?.state === 'managed'}
      <p>The microphone is turned off by whoever manages this {computerWord}. Ask them to allow it for Verenu.</p>
    {:else if main?.state === 'open'}
      <p>The microphone is turned off for Verenu. Open {where}, choose Microphone, and turn on Verenu. This screen will notice.</p>
    {:else}
      <p>Your {computerWord} will ask. Choose Allow. Verenu only listens while you {isAndroid ? 'record' : 'hold the keys'}.</p>
    {/if}
    {#if main?.state !== 'managed'}
      <div class="acts">
        <button class="btn-primary main" data-primary disabled={waiting || !main || main.state === 'checking'} onclick={() => main && permissions.request(main.id)}>
          {waiting ? 'Waiting for your answer' : main?.state === 'open' ? 'Open settings' : 'Allow microphone'}
        </button>
      </div>
    {/if}
    {#if permissions.error}<p class="note bad" role="alert">{permissions.error}</p>{/if}
  </div>
{:else}
  <h1 tabindex="-1">{allowed ? 'It can type for you now.' : 'Now let it type for you.'}</h1>
  <div>
    {#if allowed}
      <p>{extras.some((item) => item.state !== 'granted') ? 'Two more things help on some phones. Both are optional.' : 'That was the last thing it needed.'}</p>
    {:else if main?.state === 'managed'}
      <p>Accessibility is turned off by whoever manages this {computerWord}. Ask them to allow it for Verenu.</p>
    {:else if isAndroid}
      <p>Choose Verenu under Accessibility and turn it on. A small button then sits above your keyboard in every app.</p>
    {:else}
      <p>Turn on Verenu under Accessibility. That lets it put your words where your cursor is, in any app.</p>
    {/if}
    {#if allowed}
      <div class="acts"><button class="btn-primary main" data-primary onclick={onnext}>Continue</button></div>
    {:else if main?.state !== 'managed'}
      <div class="acts">
        <button class="btn-primary main" data-primary disabled={waiting || !main} onclick={() => main && permissions.request(main.id)}>{waiting ? 'Waiting for the switch' : 'Open settings'}</button>
        {#if onlater}<button class="btn-quiet main" onclick={onlater}>Later</button>{/if}
      </div>
    {/if}
    {#if stuck}
      <p class="note">Already on, and nothing happens? <button class="ui-link" disabled={permissions.busy !== null} onclick={() => permissions.resetStaleGrant()}>Clear the old switch</button> and turn it on again, or <button class="ui-link" onclick={() => permissions.restart()}>restart Verenu</button>.</p>
    {/if}
    {#if permissions.error}<p class="note bad" role="alert">{permissions.error}</p>{/if}
    {#if allowed && extras.length}
      <ul>
        {#each extras as item (item.id)}
          <li>
            <span><strong>{item.name}</strong>{item.why}</span>
            {#if item.state === 'granted'}<span class="on">On</span>
            {:else}<button class="btn-ghost" disabled={permissions.busy !== null} aria-label="Allow {item.name}" onclick={() => permissions.request(item.id)}>Allow</button>{/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}

<style>
  .bad { color: var(--danger); }
  ul { display: grid; margin: 24px 0 0; padding: 0; list-style: none; }
  li { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 12px 0; border-top: 1px solid var(--line); font-size: 14px; line-height: 1.4; }
  li strong { display: block; color: var(--ink); font-weight: 500; }
  .on { color: var(--success); font-weight: 500; }
</style>
