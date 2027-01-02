export function overlayOpen(): boolean {
  return typeof document !== 'undefined'
    && document.querySelector('[aria-haspopup][aria-expanded="true"], [role="dialog"], [aria-modal="true"]') !== null;
}
