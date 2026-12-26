<script lang="ts">
  // Test only: gives SetupFlow and TryRecorder the component they need for their effects.
  import { SetupFlow } from './setupFlow.svelte';
  import { TryRecorder } from './tryRecorder.svelte';

  let { expose }: { expose: (flow: SetupFlow, recorder: TryRecorder) => void } = $props();
  const flow = new SetupFlow();
  const recorder = new TryRecorder(() => flow.canDictate, (text) => { flow.firstWords = text; }, () => !flow.engineReady && flow.downloading);
  // svelte-ignore state_referenced_locally
  expose(flow, recorder);
</script>
