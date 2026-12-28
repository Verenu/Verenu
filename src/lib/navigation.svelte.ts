import { untrack } from 'svelte';
import { lazyComponent, type LazyComponent } from './lazyComponent.svelte';
import { isAndroid } from './platform';
import { appStore } from './stores.svelte';

export const pages = {
  insights: lazyComponent(() => import('./views/Insights.svelte')),
  contexts: lazyComponent(() => import('./views/Contexts.svelte')),
  dictionary: lazyComponent(() => import('./views/Dictionary.svelte')),
  snippets: lazyComponent(() => import('./views/Snippets.svelte')),
  style: lazyComponent(() => import('./views/Style.svelte')),
};

/** Load a page's code while the pointer is still on its way to the click. */
export function preloadPage(page: string): void {
  if (page in pages) void pages[page as keyof typeof pages].load();
}

/** Style is a page of Settings on a computer. Android keeps it with the app's own pages. */
export function openStylePage(): void {
  if (isAndroid) appStore.currentPage = 'style';
  else appStore.settingsSection = 'style';
  appStore.settingsOpen = !isAndroid;
}

/** Keep the current view until the latest requested module can render. */
export function navigation<T extends string>(
  requested: () => T,
  viewFor: (selection: T) => LazyComponent | null,
) {
  let current = $state(untrack(requested));
  let loading = $state(false);

  $effect(() => {
    const next = requested();
    const view = viewFor(next);
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    untrack(() => {
      loading = false;
      if (!view || view.component || view.error) {
        current = next;
      } else {
        timer = setTimeout(() => { loading = true; }, 150);
        void view.load().then(() => {
          if (!active) return;
          clearTimeout(timer);
          loading = false;
          current = next;
        });
      }
    });
    return () => {
      active = false;
      clearTimeout(timer);
    };
  });

  return {
    get current() { return current; },
    get pending() { return requested() !== current; },
    get loading() { return loading; },
  };
}
