import { Window } from 'happy-dom';

// Node 25 and later define a global `localStorage` that stays undefined without a
// storage file, and it hides the one happy-dom provides.
if (!globalThis.localStorage) {
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: new Window().localStorage });
}
