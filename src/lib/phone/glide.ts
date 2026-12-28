const SLOP = 12;
/** A real click follows the finger's release at once. This long without one means it is not coming. */
const WAIT = 70;

/**
 * While a list is still gliding, Android spends the next tap on stopping it, even a tap on the dock, and no
 * click arrives. The press and the release do, so this makes the click from them.
 */
export function tapWhileGliding(node: HTMLElement) {
  let press: { button: HTMLElement; x: number; y: number } | null = null;
  let waiting: ReturnType<typeof setTimeout> | undefined;
  let made: { button: HTMLElement; at: number } | null = null;
  const buttonOf = (event: Event) => (event.target as Element).closest<HTMLElement>('button:not(:disabled)');

  const down = (event: PointerEvent) => {
    const button = event.pointerType === 'touch' && event.isPrimary ? buttonOf(event) : null;
    press = button && { button, x: event.clientX, y: event.clientY };
  };
  const up = (event: PointerEvent) => {
    const from = press;
    press = null;
    if (!from || buttonOf(event) !== from.button || Math.hypot(event.clientX - from.x, event.clientY - from.y) > SLOP) return;
    clearTimeout(waiting);
    waiting = setTimeout(() => {
      made = { button: from.button, at: performance.now() };
      from.button.click();
    }, WAIT);
  };
  const cancel = () => { press = null; };
  const click = (event: MouseEvent) => {
    clearTimeout(waiting);
    // The real click was only late.
    if (event.isTrusted && made && made.button === buttonOf(event) && performance.now() - made.at < 400) event.stopPropagation();
    if (event.isTrusted) made = null;
  };

  node.addEventListener('pointerdown', down);
  node.addEventListener('pointerup', up);
  node.addEventListener('pointercancel', cancel);
  node.addEventListener('click', click, true);
  return {
    destroy() {
      clearTimeout(waiting);
      node.removeEventListener('pointerdown', down);
      node.removeEventListener('pointerup', up);
      node.removeEventListener('pointercancel', cancel);
      node.removeEventListener('click', click, true);
    },
  };
}
