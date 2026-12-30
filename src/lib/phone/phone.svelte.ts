import type { InstalledApp } from '../appMappings';
import { formatAppLabel, knownAppName } from '../views/home/helpers';
import type { Snippet } from 'svelte';
import type { icons } from '../icons';
import { EVERYWHERE_ID } from '../contextsStore.svelte';
import { appStore } from '../stores';
import { insightsSession } from '../views/insights/session.svelte';
import { haptic } from './native';

export type PhoneTab = 'home' | 'insights' | 'contexts' | 'dictionary' | 'snippets' | 'style' | 'settings';

const HOME = { id: 'home', label: 'Home', icon: 'home' } as const;
const INSIGHTS = { id: 'insights', label: 'Insights', icon: 'chart' } as const;
const SETTINGS = { id: 'settings', label: 'Settings', icon: 'settings' } as const;
type TabItem = { id: PhoneTab; label: string; icon: keyof typeof icons };

/** Style lives inside Groups. The older layout keeps its own Words, Snippets and Style pages. */
export function phoneTabs(legacy = appStore.legacyFeaturesEnabled): readonly TabItem[] {
  return legacy
    ? [HOME, INSIGHTS, { id: 'dictionary', label: 'Words', icon: 'book' }, { id: 'snippets', label: 'Snippets', icon: 'scissors' }, { id: 'style', label: 'Style', icon: 'pencil' }, SETTINGS]
    : [HOME, INSIGHTS, { id: 'contexts', label: 'Groups', icon: 'layers' }, SETTINGS];
}

/** What a tab puts in the upper row of the dock, and how to close the page it has open. */
export interface PhoneSlot {
  rootTools?: Snippet;
  pageTools?: Snippet;
  open: boolean;
  split: boolean;
  close: () => void;
  scrollTop: () => boolean;
  /** Follows the back gesture from 0 (still open) to 1 (closed). Null lets go and settles. */
  preview?: (progress: number | null) => void;
}

export const phone = $state({
  /** The phone layout is on screen. */
  on: false,
  /** Wide enough for a list beside its page, such as an unfolded Fold. */
  wide: false,
  /** The dock shows only its icons while someone reads down a page. */
  slim: false,
  keyboard: false,
  /** The open group, or null for the list. */
  group: null as number | null,
  slots: {} as Partial<Record<PhoneTab, PhoneSlot>>,
});

export function currentTab(): PhoneTab {
  if (appStore.settingsOpen) return 'settings';
  return appStore.currentPage === 'style' && !appStore.legacyFeaturesEnabled ? 'contexts' : appStore.currentPage;
}

export const currentSlot = (): PhoneSlot | undefined => phone.slots[currentTab()];

function show(tab: PhoneTab): void {
  if (tab === 'settings') {
    appStore.settingsOpen = true;
    return;
  }
  appStore.settingsOpen = false;
  appStore.currentPage = tab;
}

/** Tapping the tab you are on goes back to its first page, then to the top. */
export function goTab(tab: PhoneTab): void {
  if (tab !== currentTab()) {
    haptic('light');
    phone.slim = false;
    show(tab);
    return;
  }
  const slot = currentSlot();
  if (slot?.open && !slot.split) {
    haptic('light');
    slot.close();
  } else if (slot?.scrollTop()) haptic('light');
}

/** Saved links and older pages point at Style, which is the Everywhere group here. */
export function foldStyleIntoGroups(): void {
  if (appStore.currentPage !== 'style' || appStore.legacyFeaturesEnabled) return;
  phone.group = EVERYWHERE_ID;
  appStore.currentPage = 'contexts';
}

export function resetPhone(): void {
  phone.group = null;
  phone.slim = false;
  insightsSession.tab = null;
}

/** "com.google.android.keep" as "Keep", for an app that is not installed here, such as one from another phone. */
function packageLabel(name: string): string | null {
  if (!/^[a-z]\w*(\.[a-z]\w*)+$/i.test(name)) return null;
  const parts = name.split('.').slice(1).filter((part) => !/^(android|apps?|mobile|client|main)$/i.test(part));
  const word = parts[parts.length - 1]?.replace(/_+/g, ' ');
  return word ? word[0].toUpperCase() + word.slice(1) : null;
}

export function phoneAppLabel(app: string, installed: InstalledApp[]): string {
  const known = knownAppName(app, installed);
  if (known) return known;
  const label = formatAppLabel(app);
  return label.toLowerCase() === app.toLowerCase() ? packageLabel(app) ?? label : label;
}
