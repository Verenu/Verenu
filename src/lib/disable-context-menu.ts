export function disableBrowserContextMenu() {
  const handler = (event: MouseEvent) => {
    if (!event.defaultPrevented) {
      event.preventDefault();
    }
  };
  document.addEventListener('contextmenu', handler);
}
