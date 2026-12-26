// Cargo rebuilds the app crate whenever the Tauri CLI's merged config changes.
// Browser sessions compile this shared config, then load their own at startup.
export const sharedTauriConfig = {
  identifier: 'com.verenu.session.shared',
  build: { devUrl: 'http://127.0.0.1:1420', beforeDevCommand: '' },
  app: {
    withGlobalTauri: false,
    windows: [{ label: 'main', title: 'Verenu dev worker', url: '/', visible: false }],
    security: { devCsp: null },
  },
};

export function sessionTauriConfig({ id, localUrl, native = false }) {
  return {
    identifier: `com.verenu.session.${id.toLowerCase()}`,
    build: { devUrl: localUrl, beforeDevCommand: '' },
    app: {
      withGlobalTauri: native,
      windows: [{ label: 'main', title: 'Verenu dev worker', url: '/', width: 1320, height: 860, visible: native }],
      security: {
        devCsp: null,
        ...(native ? { capabilities: ['default', 'pill', { identifier: 'native-test', windows: ['main'], local: true, remote: { urls: [`${localUrl}/*`] }, permissions: ['wdio:default', 'wdio-webdriver:default'] }] } : {}),
      },
    },
  };
}

// How to start the backend. `config` is the session's own config file and
// `shared` holds sharedTauriConfig.
export function sessionLaunch({ native = false, prebuilt, config, shared }) {
  if (prebuilt) return { waitForFrontend: true, env: { VERENU_DEV_TAURI_CONFIG: config } };
  // Native-test permissions name the session's origin, so they are compiled in.
  if (native) return { waitForFrontend: false, env: {}, cli: ['dev', '--features', 'native-testing', '--no-watch', '--config', config] };
  return {
    // The CLI would wait on the shared devUrl, which nothing serves.
    waitForFrontend: true,
    env: { VERENU_DEV_TAURI_CONFIG: config },
    cli: ['dev', '--features', 'dev-session', '--no-watch', '--no-dev-server-wait', '--config', shared],
  };
}
