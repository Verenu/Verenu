import { invoke, isTauriRuntime } from './tauri';

export type FrontendLogSource = 'window.error' | 'unhandledrejection' | 'console.error' | 'console.warn';

export const FRONTEND_LOG_LIMIT = 50;
export const FRONTEND_LOG_WINDOW_MS = 60_000;

export function formatForwardedValue(value: unknown): string {
  if (value instanceof Error) return `${value.name}: ${value.message}`;
  if (typeof value === 'string') return value;
  try {
    const text = JSON.stringify(value);
    return text === undefined ? String(value) : text;
  } catch {
    return String(value);
  }
}

/**
 * Browsers raise this as an error when a size observer changes sizes again in the same frame. They finish the work in
 * the next frame, so nothing is lost and there is nothing to fix.
 */
export const isObserverLoopNotice = (message: string | undefined): boolean => /^ResizeObserver loop /.test(message ?? '');

export function formatForwardedArgs(args: unknown[]): string {
  return args.map(formatForwardedValue).join(' ');
}

export function createForwardLimiter(limit = FRONTEND_LOG_LIMIT, windowMs = FRONTEND_LOG_WINDOW_MS, now = Date.now) {
  const sent: number[] = [];
  return (): boolean => {
    const at = now();
    while (sent.length > 0 && at - sent[0] >= windowMs) sent.shift();
    if (sent.length >= limit) return false;
    sent.push(at);
    return true;
  };
}

export function installFrontendLogForwarding(
  send: (level: 'error' | 'warn', source: FrontendLogSource, message: string) => Promise<unknown> = (level, source, message) =>
    invoke('frontend_log', { level, source, message }),
  target: Pick<Window, 'addEventListener'> & { console: Console } = window as Window & { console: Console },
): void {
  const allow = createForwardLimiter();

  const forward = (level: 'error' | 'warn', source: FrontendLogSource, message: string) => {
    if (!allow()) return;
    try {
      void Promise.resolve(send(level, source, message)).catch(() => {});
    } catch {
    }
  };

  target.addEventListener('error', (event: ErrorEvent) => {
    if (isObserverLoopNotice(event.message)) return;
    const where = event.filename ? ` at ${event.filename}:${event.lineno}:${event.colno}` : '';
    forward('error', 'window.error', `${event.message || 'error'}${where}`);
  });
  target.addEventListener('unhandledrejection', (event: PromiseRejectionEvent) => {
    forward('error', 'unhandledrejection', formatForwardedValue(event.reason));
  });

  const originalError = target.console.error.bind(target.console);
  const originalWarn = target.console.warn.bind(target.console);
  target.console.error = (...args: unknown[]) => {
    originalError(...args);
    forward('error', 'console.error', formatForwardedArgs(args));
  };
  target.console.warn = (...args: unknown[]) => {
    originalWarn(...args);
    forward('warn', 'console.warn', formatForwardedArgs(args));
  };
}

export function installFrontendLogForwardingIfTauri(): void {
  if (isTauriRuntime()) installFrontendLogForwarding();
}
