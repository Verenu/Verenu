/** Whether a menu or dialog is open, which Escape closes before anything on the page under it. */
export function overlayOpen(): boolean {
  return typeof document !== 'undefined'
    && document.querySelector('[aria-haspopup][aria-expanded="true"], [role="dialog"], [aria-modal="true"]') !== null;
}
