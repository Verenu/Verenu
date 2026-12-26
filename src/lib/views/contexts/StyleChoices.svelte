<script lang="ts">
  import Icon from '../../components/Icon.svelte';

  type Choice = { id: string; name: string; desc: string; sample: string };

  let { label, choices, value, onpick, onedit, editLabel }: {
    label: string;
    choices: Choice[];
    value: string;
    onpick: (id: string) => void;
    /** Opens the prompt behind a choice. Leave it out where the prompt cannot be edited. */
    onedit?: (id: string, event: MouseEvent) => void;
    editLabel?: (choice: Choice) => string;
  } = $props();
</script>

<!-- The same sentence at every setting, one under the other, so the difference is the only thing that moves. -->
<div class="style-grid" role="group" aria-label={label}>
  {#each choices as choice (choice.id)}
    <div class="style-card-wrap" class:editable={onedit}>
      <button type="button" class="style-card" class:active={value === choice.id} aria-pressed={value === choice.id} onclick={() => onpick(choice.id)}>
        <span class="style-radio" aria-hidden="true"></span>
        <span class="style-copy">
          <span class="style-card-title">{choice.name}</span>
          <span class="desc">{choice.desc}</span>
        </span>
        <span class="style-sample" dir="auto">{choice.sample}</span>
      </button>
      {#if onedit && choice.id !== 'none'}
        <button type="button" class="btn-quiet btn-compact style-edit" aria-label={editLabel?.(choice) ?? `Edit ${choice.name}`} title={editLabel?.(choice) ?? `Edit ${choice.name}`} onclick={(event) => onedit(choice.id, event)}>
          <span class="style-edit-label">Edit</span><Icon name="pencil" size={14} />
        </button>
      {/if}
    </div>
  {/each}
</div>

<style>
  .style-grid { container: style-choices / inline-size; }
  .style-card-wrap { position: relative; }
  .style-card-wrap + .style-card-wrap::before { content: ''; position: absolute; z-index: 1; top: 0; left: 46px; right: 0; height: 1px; background: var(--line-soft); }
  .style-card { display: grid; grid-template-columns: 18px minmax(150px, 0.7fr) minmax(0, 1.3fr); align-items: center; gap: 4px var(--s-3); width: 100%; min-height: 64px; padding: 11px var(--s-4); border: 0; background: transparent; color: inherit; font: inherit; text-align: left; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .editable .style-card { padding-right: 84px; }
  .style-card:hover { background: var(--control-hover); }
  .style-card-wrap:first-child .style-card { border-radius: calc(var(--r-md) - 1px) calc(var(--r-md) - 1px) 0 0; }
  .style-card-wrap:last-child .style-card { border-radius: 0 0 calc(var(--r-md) - 1px) calc(var(--r-md) - 1px); }
  .style-card:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }

  .style-radio { display: grid; place-items: center; width: 16px; height: 16px; border: 1.5px solid var(--line-strong); border-radius: 50%; transition: border-color var(--ui-duration-fast) var(--ui-ease-out); }
  .style-radio::after { content: ''; width: 8px; height: 8px; border-radius: 50%; background: var(--accent); opacity: 0; transform: scale(0.4); transition: opacity var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-fast) var(--ui-ease-out); }
  .style-card.active .style-radio { border-color: var(--accent); }
  .style-card.active .style-radio::after { opacity: 1; transform: none; }

  .style-copy { display: flex; flex-direction: column; gap: 1px; min-width: 0; }
  .style-card-title { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; line-height: 1.4; }
  .desc { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; }
  .style-sample { min-width: 0; color: var(--ink-mute); font-size: var(--fs-body); line-height: 1.5; overflow-wrap: anywhere; text-wrap: pretty; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  .style-card.active .style-card-title { font-weight: 600; }
  .style-card.active .style-sample { color: var(--ink-strong); }

  /* The pencil is always there. Its label joins it once the row is pointed at or focused, and stays on touch screens. */
  .style-edit { position: absolute; top: 50%; right: 8px; translate: 0 -50%; gap: 6px; padding-inline: 8px; color: var(--ink-mute); }
  .style-edit-label { opacity: 0; transition: opacity var(--ui-duration-fast) var(--ui-ease-out); }
  .style-card-wrap:hover .style-edit-label, .style-card-wrap:focus-within .style-edit-label { opacity: 1; }
  @media (hover: none) { .style-edit-label { opacity: 1; } }

  @container style-choices (max-width: 560px) {
    .style-card { grid-template-columns: 18px minmax(0, 1fr); align-items: start; }
    .style-radio { margin-top: 2px; }
    .style-sample { grid-column: 2; }
    .style-edit { top: 6px; translate: 0 0; }
  }
</style>
