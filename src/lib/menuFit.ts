/**
 * Opens a menu toward the side with room, and never past the edge of the area that scrolls or holds it.
 * It fits itself again when the window changes size. The menu sits inside its trigger's wrapper.
 */
export function fitMenu(menu: HTMLElement, preferAbove = false) {
  const wrapper = menu.parentElement!;
  function place() {
    const trigger = wrapper.getBoundingClientRect();
    let [top, bottom] = [0, innerHeight];
    for (let el = wrapper.parentElement; el; el = el.parentElement) {
      if (getComputedStyle(el).overflowY === 'visible') continue;
      const box = el.getBoundingClientRect();
      [top, bottom] = [Math.max(top, box.top), Math.min(bottom, box.bottom)];
    }
    const room = { above: trigger.top - top - 12, below: bottom - trigger.bottom - 12 };
    menu.style.maxHeight = '';
    const cap = parseFloat(getComputedStyle(menu).maxHeight) || Infinity;
    const wanted = Math.min(menu.scrollHeight + 2, cap);
    const above = preferAbove ? room.above >= wanted || room.above >= room.below : room.below < wanted && room.above > room.below;
    menu.classList.toggle('open-above', above);
    menu.style.maxHeight = `${Math.max(120, Math.min(cap, above ? room.above : room.below))}px`;
  }
  place();
  window.addEventListener('resize', place);
  return { destroy: () => window.removeEventListener('resize', place) };
}
