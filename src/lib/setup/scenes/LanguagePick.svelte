<script lang="ts">
  import CompactSelect from '../../components/CompactSelect.svelte';
  import { transcriptionLanguages, type TranscriptionLanguageCode } from '../../transcriptionLanguages';
  import type { SetupFlow } from '../setupFlow.svelte';

  let { flow }: { flow: SetupFlow } = $props();
  const options = [...transcriptionLanguages]
    .sort((a, b) => a.label.localeCompare(b.label))
    .map((language) => ({ value: language.code as TranscriptionLanguageCode, label: language.label }));
</script>

<div class="language">
  <span aria-hidden="true">I speak</span>
  <CompactSelect value={flow.language} {options} label="Language you speak" onchange={(value) => (flow.language = value)} openAbove />
</div>

<style>
  .language { display: flex; align-items: center; gap: 8px; margin-top: 18px; font-size: 15px; color: var(--ink-mute); }
</style>
