export type ScrollEdgeCallback = (top: boolean, bottom: boolean, node: HTMLElement) => void;

/** Tells whether there is more above or below. Content that loads or opens later counts too, not only scrolling. */
export function scrollEdges(node: HTMLElement, onChange: ScrollEdgeCallback) {
  let callback = onChange;
  const update = () => {
    const { scrollTop, scrollHeight, clientHeight } = node;
    callback(scrollTop > 4, scrollTop + clientHeight < scrollHeight - 4, node);
  };
  update();
  node.addEventListener('scroll', update, { passive: true });
  const sizes = new ResizeObserver(update);
  sizes.observe(node);
  // The content is replaced when the page changes, so watch whatever is in there now.
  const watchContent = () => { for (const child of node.children) sizes.observe(child); };
  watchContent();
  const content = new MutationObserver((changes) => {
    for (const change of changes) for (const gone of change.removedNodes) if (gone instanceof Element) sizes.unobserve(gone);
    watchContent();
    update();
  });
  content.observe(node, { childList: true });
  return {
    update(next: ScrollEdgeCallback) {
      callback = next;
      update();
    },
    destroy() {
      node.removeEventListener('scroll', update);
      sizes.disconnect();
      content.disconnect();
    },
  };
}
