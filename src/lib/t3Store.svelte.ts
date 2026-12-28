import { invoke } from './tauri';
import { formatIpcError } from './errors';
import { startPolling } from './polling';
import type { T3DictionarySync } from './components/settings/t3Dictionary';

export type T3Skill = { name: string; displayName?: string; description?: string };
export type T3Catalog = { id: string; label: string; providerInstanceId: string; workspaceId: string; revision: string; skills: T3Skill[] };
export type T3Connection = {
  id: string; label: string; version: string; expiresAt: number; fetchedAt: number;
  selectedCatalog: string | null; catalogs: T3Catalog[]; error: string | null;
  excludedSkills?: string[]; scopes?: string[]; dictionary?: T3DictionarySync;
};
export type T3Status = { minimumVersion: string; connection: T3Connection | null; skills: T3Skill[] };
export const t3State = $state({
  status: null as T3Status | null,
  loading: false,
  connecting: false,
  error: '',
  notice: '',
});

let sequence = 0;
let appliedSequence = 0;
let pending = 0;
let mutationEpoch = 0;
let pendingMutations = 0;
let strongMutationEpoch = 0;
let pendingStrongMutations = 0;
let latestStrongMutation = 0;
let latestPull = 0;
let pendingExclusions = 0;
let exclusionEpoch = 0;
let exclusionQueue: Promise<void> = Promise.resolve();
const STRONG_MUTATIONS = new Set(['connect_t3', 'select_t3_catalog', 'disconnect_t3']);

export async function updateT3(command = 'get_t3_skills', args?: Record<string, unknown>, options: { background?: boolean } = {}): Promise<boolean> {
  const request = ++sequence;
  const strongMutation = STRONG_MUTATIONS.has(command);
  const pull = command === 'pull_t3_skills';
  const mutation = strongMutation || pull;
  if (mutation) {
    mutationEpoch++;
    pendingMutations++;
  }
  if (strongMutation) {
    strongMutationEpoch++;
    pendingStrongMutations++;
    latestStrongMutation = request;
  } else if (pull) {
    latestPull = request;
  }
  const epoch = mutationEpoch;
  const exclusionEpochAtStart = exclusionEpoch;
  const exclusionPendingAtStart = pendingExclusions > 0;
  const strongEpoch = strongMutationEpoch;
  const pullStartedDuringStrongMutation = pull && pendingStrongMutations > 0;
  const readDuringMutation = !mutation && pendingMutations > 0;
  const canApply = () => strongMutation
    ? request === latestStrongMutation
    : pull
      ? !pullStartedDuringStrongMutation && strongEpoch === strongMutationEpoch && request === latestPull && request > appliedSequence
      : !readDuringMutation && pendingMutations === 0 && epoch === mutationEpoch && request > appliedSequence;
  if (!options.background) {
    pending++;
    t3State.loading = true;
    t3State.error = '';
    if (command !== 'connect_t3') t3State.notice = '';
  }
  try {
    const result = await invoke<T3Status>(command, args);
    if (canApply()) {
      const pendingSelection = pendingExclusions > 0 || exclusionPendingAtStart || exclusionEpoch !== exclusionEpochAtStart ? t3State.status?.connection?.excludedSkills : undefined;
      t3State.status = result;
      if (pendingSelection && result.connection) result.connection.excludedSkills = pendingSelection;
      appliedSequence = Math.max(appliedSequence, request);
      t3State.error = '';
    }
    return true;
  } catch (error) {
    if (canApply()) {
      t3State.error = formatIpcError(error, 'Could not update T3 skills.');
      appliedSequence = Math.max(appliedSequence, request);
    }
    return false;
  } finally {
    if (mutation) pendingMutations--;
    if (strongMutation) pendingStrongMutations--;
    if (!options.background) {
      pending--;
      t3State.loading = pending > 0;
    }
  }
}

export async function connectT3(pairingLink: string): Promise<boolean> {
  t3State.connecting = true;
  t3State.notice = 'Connecting to T3 Code…';
  try {
    const ok = await updateT3('connect_t3', { pairingLink });
    const label = t3State.status?.connection?.label;
    t3State.notice = ok && label
      ? `Connected to ${label}.${t3State.status?.skills.length ? ' Skills are ready to use in T3 Code.' : ' No skills were reported yet.'}`
      : ok ? 'Connected to T3 Code.' : '';
    return ok;
  } finally {
    t3State.connecting = false;
  }
}

/** Stops waiting for T3 Code. The pairing in use stays. */
export function cancelT3Connect(): void {
  void invoke('cancel_t3_connect').catch(() => {});
}

export function startT3Refresh(): () => void {
  return startPolling(() => updateT3('pull_t3_skills', { force: false }, { background: true }), 60_000, { hiddenIntervalMs: 60_000 }).stop;
}


/** Include or exclude skill names from what is sent to the cleanup model. Applies instantly, then saves in order. */
export function setSkillsExcluded(names: readonly string[], excluded: boolean): Promise<void> {
  const connection = t3State.status?.connection;
  if (!connection) return Promise.resolve();
  const touched = new Set(names.map((name) => name.toLowerCase()));
  const kept = (connection.excludedSkills ?? []).filter((name) => !touched.has(name.toLowerCase()));
  connection.excludedSkills = excluded ? [...kept, ...names] : kept;
  pendingExclusions++;
  exclusionEpoch++;
  exclusionQueue = exclusionQueue.then(async () => {
    try {
      await invoke<T3Status>('set_t3_excluded_skills', { names: [...(t3State.status?.connection?.excludedSkills ?? [])] });
    } catch (error) {
      const message = formatIpcError(error, 'Could not save the skill selection.');
      pendingExclusions--;
      await updateT3('get_t3_skills', undefined, { background: true });
      t3State.error = message;
      return;
    }
    pendingExclusions--;
  });
  return exclusionQueue;
}
