<script lang="ts">
  import AppIcon from '../components/AppIcon.svelte';
  import Icon from '../components/Icon.svelte';
  import SiteIcon from '../components/SiteIcon.svelte';
  import { fmtTime, type Entry } from '../views/home/helpers';

  /** One dictation. Tapping the text opens it in place, with what can be done to it right below. */
  let { entry, label, open, copied, when = '', query = '', ontoggle, oncopy, onshare, onmore }: {
    entry: Entry;
    /** The app or website it went to. */
    label: string;
    open: boolean;
    copied: boolean;
    /** The day, where the list has no day headings. */
    when?: string;
    /** Marks what was searched for. */
    query?: string;
    ontoggle: () => void;
    oncopy: () => void;
    onshare: () => void;
    onmore: () => void;
  } = $props();

  const parts = $derived.by(() => {
    const text = entry.clean_text;
    const q = query.trim();
    const at = q ? text.toLowerCase().indexOf(q.toLowerCase()) : -1;
    if (at < 0) return null;
    // Start near the match, so it is inside the few lines that show.
    const from = open || at < 70 ? 0 : text.lastIndexOf(' ', at - 40) + 1;
    return { before: `${from ? '… ' : ''}${text.slice(from, at)}`, hit: text.slice(at, at + q.length), after: text.slice(at + q.length) };
  });
</script>

<article class="entry" class:open data-entry={entry.id}>
  <button type="button" class="entry-main" aria-expanded={open} onclick={ontoggle}>
    <span class="entry-text" dir="auto">{#if parts}{parts.before}<mark>{parts.hit}</mark>{parts.after}{:else}{entry.clean_text}{/if}</span>
    <span class="entry-meta">
      {#if entry.website_domain}<SiteIcon domain={entry.website_domain} size={20} />{:else}<AppIcon exe={entry.app_name ?? '?'} {label} size={20} />{/if}
      <span class="entry-app">{label}</span>
      <time>{when ? `${when}, ` : ''}{fmtTime(entry.created_at)}</time>
    </span>
  </button>
  {#if open}
    <div class="entry-actions">
      <button type="button" class="ph-btn main" onclick={oncopy}><Icon name={copied ? 'check' : 'copy'} size={20} /><span aria-live="polite">{copied ? 'Copied' : 'Copy'}</span></button>
      <button type="button" class="ph-btn icon" aria-label="Share" onclick={onshare}><Icon name="upload" size={22} /></button>
      <button type="button" class="ph-btn icon" aria-label="More" aria-haspopup="dialog" onclick={onmore}><Icon name="more" size={22} /></button>
    </div>
  {/if}
</article>

<style>
  .entry { padding: 4px 0; content-visibility: auto; contain-intrinsic-size: auto 132px; transition: opacity 220ms; }
  .entry-main { display: block; width: 100%; margin: 0; padding: 12px 0; border: 0; border-radius: 6px; background: none; color: var(--ink); font: inherit; text-align: left; transition: opacity 160ms; }
  .entry-main:active { opacity: 0.55; }
  .entry-main:focus-visible { outline: 2px solid var(--focus); outline-offset: 4px; }
  .entry-text { display: -webkit-box; overflow: hidden; font-size: 18px; line-height: 1.48; letter-spacing: -0.005em; overflow-wrap: anywhere; white-space: pre-line; -webkit-box-orient: vertical; -webkit-line-clamp: 3; line-clamp: 3; }
  .open .entry-text { display: block; }
  .entry-meta { display: flex; align-items: center; gap: 8px; min-width: 0; margin-top: 10px; color: var(--ink-mute); font-size: 14px; font-weight: 500; line-height: 20px; }
  .entry-app { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  time { flex: none; margin-left: auto; font-weight: 400; font-variant-numeric: tabular-nums; }
  mark { border-radius: 3px; background: var(--voice); color: var(--paper); }
  .entry-actions { display: flex; gap: 8px; padding: 4px 0 16px; animation: actions-in 240ms 40ms var(--ui-ease-out) backwards; }
  @keyframes actions-in { from { opacity: 0; transform: translate3d(0, -10px, 0); } }
  @media (prefers-reduced-motion: reduce) { .entry-actions { animation: none; } }
</style>
