export function createListenerScope() {
  let disposed = false;
  const unlisteners: Array<() => void> = [];
  return {
    track(registration: Promise<() => void>): Promise<void> {
      return registration.then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      });
    },
    dispose(): void {
      disposed = true;
      for (const unlisten of unlisteners.splice(0)) unlisten();
    },
  };
}

export function createListenerStarter(
  failure: string,
  register: (track: (registration: Promise<() => void>) => Promise<void>) => Promise<void>,
) {
  let current: ReturnType<typeof createListenerScope> | null = null;
  return (): (() => void) => {
    if (current) return () => {};
    const scope = createListenerScope();
    current = scope;
    const stop = () => {
      if (current === scope) current = null;
      scope.dispose();
    };
    register(scope.track).catch((err) => {
      console.error(failure, err);
      stop();
    });
    return stop;
  };
}
