<script lang="ts">
  import { SetupFlow } from './setupFlow.svelte';
  import { TryRecorder } from './tryRecorder.svelte';

  let { expose, shown = true }: { expose: (flow: SetupFlow, recorder: TryRecorder) => void; shown?: boolean } = $props();
  const flow = new SetupFlow();
  const recorder = new TryRecorder(() => flow.canDictate, (text) => { flow.firstWords = text; }, () => !flow.engineReady && flow.downloading);
  // svelte-ignore state_referenced_locally
  if (shown) recorder.visit(true);
  // svelte-ignore state_referenced_locally
  expose(flow, recorder);
</script>
