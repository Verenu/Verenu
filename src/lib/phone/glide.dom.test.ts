import { describe, expect, it, vi } from 'vitest';
import { tapWhileGliding } from './glide';

describe('tapWhileGliding', () => {
  class Point extends MouseEvent { pointerType = 'touch'; isPrimary = true; }
  function dock() {
    const node = document.createElement('div');
    node.innerHTML = '<button>One</button><button>Two</button>';
    document.body.append(node);
    const [one, two] = node.querySelectorAll('button');
    const clicked: string[] = [];
    node.addEventListener('click', (event) => clicked.push((event.target as Element).textContent ?? ''));
    const action = tapWhileGliding(node);
    const send = (target: Element, type: string, clientX = 10) => target.dispatchEvent(new Point(type, { bubbles: true, clientX, clientY: 10 }));
    return { one, two, clicked, send, action, end: () => { action.destroy(); node.remove(); vi.useRealTimers(); } };
  }
  it('makes the click Android spent on stopping a list, and only one', () => {
    vi.useFakeTimers();
    const { one, two, clicked, send, end } = dock();
    send(one, 'pointerdown'); send(one, 'pointerup');
    vi.advanceTimersByTime(200);
    expect(clicked).toEqual(['One']);
    send(two, 'pointerdown'); send(two, 'pointerup'); two.click();
    vi.advanceTimersByTime(200);
    expect(clicked).toEqual(['One', 'Two']);
    end();
  });
  it('ignores a finger that moved, left the button, or was taken over by a swipe', () => {
    vi.useFakeTimers();
    const { one, two, clicked, send, end } = dock();
    send(one, 'pointerdown'); send(one, 'pointerup', 60);
    send(one, 'pointerdown'); send(two, 'pointerup');
    send(one, 'pointerdown'); send(one, 'pointercancel'); send(one, 'pointerup');
    vi.advanceTimersByTime(200);
    expect(clicked).toEqual([]);
    end();
  });
});
