// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { isTopModal } from './modalFocus';

function dialog(zIndex: number, inert = false): HTMLElement {
  const node = document.createElement('div');
  node.setAttribute('aria-modal', 'true');
  node.style.zIndex = String(zIndex);
  node.toggleAttribute('inert', inert);
  document.body.append(node);
  return node;
}

afterEach(() => { document.body.innerHTML = ''; });

describe('isTopModal', () => {
  it('gives Escape to the highest dialog, whatever the order in the page', () => {
    const approval = dialog(161);
    const editor = dialog(71);
    expect([isTopModal(approval), isTopModal(editor)]).toEqual([true, false]);
  });

  it('gives it to the later of two on the same layer, and skips one that is closing', () => {
    const first = dialog(71);
    const second = dialog(71);
    expect([isTopModal(first), isTopModal(second)]).toEqual([false, true]);
    second.setAttribute('inert', '');
    expect(isTopModal(first)).toBe(true);
  });

  it('counts the layer of a wrapper', () => {
    const drawer = document.createElement('div');
    drawer.style.zIndex = '70';
    document.body.append(drawer);
    const inside = dialog(0);
    inside.style.zIndex = '';
    drawer.append(inside);
    expect(isTopModal(inside)).toBe(true);
    dialog(161);
    expect(isTopModal(inside)).toBe(false);
  });
});
