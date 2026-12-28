<script lang="ts">
  import canonicalMark from '../../../../src-tauri/icons/verenu-mark.svg?raw';

  // Drawn more than once on some pages, so it cannot keep an id.
  const mark = canonicalMark.replace(/ id="[^"]*"/g, '').replace('<svg ', '<svg class="verenu-mark" ');
</script>

{@html mark}

<style>
  :global(.verenu-mark) {
    display: block;
    width: 100%;
    height: 100%;
    overflow: visible;
  }
</style>
