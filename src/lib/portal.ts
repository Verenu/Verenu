/** Moves an element out of its page, to the end of the body unless a place is given. */
export function portal(node: HTMLElement, place?: HTMLElement | null) {
  const target = place ?? document.body;
  const placeholder = document.createComment('portal');
  node.parentNode?.insertBefore(placeholder, node);
  target.appendChild(node);

  return {
    destroy() {
      node.remove();
      placeholder.remove();
    },
  };
}
