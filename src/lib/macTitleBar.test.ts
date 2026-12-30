import { describe, expect, it } from 'vitest';
import config from '../../src-tauri/tauri.conf.json';
import traySource from '../../src-tauri/src/app_tray.rs?raw';

describe('macOS title bar', () => {
  it('lets the app draw up to the top of the window, and keeps it that way after a theme change', () => {
    const main = config.app.windows.find((window) => window.label === 'main');
    expect(main).toMatchObject({ titleBarStyle: 'Overlay', hiddenTitle: true, trafficLightPosition: { x: 15, y: 20 } });
    // This runs again on every theme change, and any other style puts a bar above the app.
    expect(traySource).not.toContain('set_title_bar_style');
  });
});
