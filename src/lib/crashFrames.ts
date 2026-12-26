/** A position in a built interface file. The backend turns it into a source file and line. */
export interface BundlePosition {
  chunk: string;
  line: number;
  column: number;
}

const POSITION = /\/assets\/([\w.-]+\.js):(\d{1,7}):(\d{1,7})/g;
const MAX_FRAMES = 32;

/**
 * Reads bundle positions out of an error, innermost first. The message and
 * function names in a stack are not kept. `event` covers errors without a stack.
 */
export function crashFrames(cause: unknown, event?: Pick<ErrorEvent, 'filename' | 'lineno' | 'colno'>): BundlePosition[] {
  // Chromium puts the message at the top of the stack, and it could hold something that looks like a frame.
  const stack = cause instanceof Error && typeof cause.stack === 'string' ? cause.stack.replace(`: ${cause.message}`, '') : '';
  const read = (text: string) =>
    [...text.matchAll(POSITION)].slice(0, MAX_FRAMES).map(([, chunk, line, column]) => ({
      chunk,
      line: Number(line),
      column: Number(column),
    }));
  const frames = read(stack);
  return frames.length || !event ? frames : read(`${event.filename}:${event.lineno}:${event.colno}`);
}
