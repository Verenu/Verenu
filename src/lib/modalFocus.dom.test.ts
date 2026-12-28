// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { isTopModal, modalFocusTrap } from './modalFocus';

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

describe('modalFocusTrap', () => {
  const opener = () => {
    const button = document.createElement('button');
    document.body.append(button);
    button.focus();
    return button;
  };

  it('gives the focus back to what opened it', () => {
    const button = opener();
    const sheet = dialog(71);
    sheet.tabIndex = -1;
    const trap = modalFocusTrap(sheet, { active: true, initialFocus: () => sheet });
    expect(document.activeElement).toBe(sheet);
    sheet.setAttribute('inert', '');
    trap.destroy();
    expect(document.activeElement).toBe(button);
  });

  it('leaves the focus in a dialog that opened while this one was closing', () => {
    opener();
    const [closing, next] = [dialog(71), dialog(71)];
    closing.tabIndex = next.tabIndex = -1;
    const trap = modalFocusTrap(closing, { active: true, initialFocus: () => closing });
    closing.setAttribute('inert', '');
    modalFocusTrap(next, { active: true, initialFocus: () => next });
    trap.destroy();
    expect(document.activeElement).toBe(next);
  });
});
