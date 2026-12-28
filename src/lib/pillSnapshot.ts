export type PillSnapshot = {
  state: string;
  context: string | null;
  /** The context names an app that is recording, not a Context. */
  context_is_app?: boolean;
  message: string | null;
  stage: string | null;
  cleanup?: string | null;
  monitor_scale?: number | null;
  edge?: string;
  /** Length of the earlier recording that this one continues. */
  carried_ms?: number;
  /** What the pipeline has done so far, read by `readSteps`. */
  steps?: unknown;
  revision: number;
  state_revision: number;
  context_revision: number;
  message_revision: number;
  stage_revision: number;
};

export function createPillSnapshotReceiver(handlers: {
  state: (state: string) => void;
  context: (context: string | null, state: string, isApp: boolean) => void;
  message: (message: string | null) => void;
  stage: (stage: string | null) => void;
  /** Runs first on every accepted snapshot, before a new state is shown. */
  placement?: (snapshot: PillSnapshot) => void;
  /** Runs last on every accepted snapshot. */
  details?: (snapshot: PillSnapshot) => void;
}) {
  let revision = -1;
  let stateRevision = -1;
  let contextRevision = -1;
  let messageRevision = -1;
  let stageRevision = -1;

  return (value: unknown) => {
    if (!isPillSnapshot(value) || value.revision <= revision) return;
    revision = value.revision;
    handlers.placement?.(value);
    if (value.message_revision > messageRevision) {
      messageRevision = value.message_revision;
      handlers.message(value.message);
    }
    if (value.state_revision > stateRevision) {
      stateRevision = value.state_revision;
      handlers.state(value.state || 'idle');
    }
    if (value.context_revision > contextRevision) {
      contextRevision = value.context_revision;
      handlers.context(value.context, value.state || 'idle', value.context_is_app === true);
    }
    if (value.stage_revision > stageRevision) {
      stageRevision = value.stage_revision;
      handlers.stage(value.stage);
    }
    handlers.details?.(value);
  };
}

function isPillSnapshot(value: unknown): value is PillSnapshot {
  if (typeof value !== 'object' || value === null) return false;
  const item = value as Record<string, unknown>;
  const optionalString = (entry: unknown) => entry === null || typeof entry === 'string';
  const revision = item.revision;
  return typeof item.state === 'string' && optionalString(item.context) &&
    optionalString(item.message) && optionalString(item.stage) &&
    typeof revision === 'number' && Number.isSafeInteger(revision) && revision >= 0 &&
    ['state_revision', 'context_revision', 'message_revision', 'stage_revision'].every((key) => {
      const n = item[key];
      return typeof n === 'number' && Number.isSafeInteger(n) && n >= 0 && n <= revision;
    });
}
