import type { icons } from './icons';
import { isAndroid } from './platform';

export type SettingsSectionId =
  | 'general'
  | 'text'
  | 'style'
  | 'advanced'
  | 'subapps'
  | 'apps'
  | 'keys'
  | 'models'
  | 'privacy'
  | 'sync'
  | 'integrations'
  | 'permissions'
  | 'developer'
  | 'appearance'
  | 'about';

interface SettingsSection {
  id: SettingsSectionId;
  label: string;
  icon: keyof typeof icons;
  group: string;
  macOnly?: boolean;
  devOnly?: boolean;
  legacyOnly?: boolean;
  desktopOnly?: boolean;
}

// Ids are stable: the tray, setup, and saved links open sections by id. Only labels and order change.
const SETTINGS_SECTIONS: readonly SettingsSection[] = [
  { id: 'general',      label: 'General',            icon: 'sliders', group: 'Dictation' },
  { id: 'models',       label: 'Models & providers', icon: 'cpu',     group: 'Dictation' },
  { id: 'advanced',     label: 'Microphone & sound', icon: 'mic',     group: 'Dictation' },
  { id: 'text',         label: 'Text',               icon: 'type',    group: 'Dictation' },
  // Android keeps Style inside Groups, or as its own page in the older layout.
  { id: 'style',        label: 'Style',              icon: 'pencil',  group: 'Dictation', desktopOnly: true },
  { id: 'subapps',      label: 'Sub-apps',           icon: 'apps',    group: 'Dictation', desktopOnly: true },
  { id: 'apps',         label: 'App Mappings',       icon: 'apps',    group: 'Dictation', legacyOnly: true },
  { id: 'privacy',      label: 'Privacy',            icon: 'lock',    group: 'Your data' },
  { id: 'sync',         label: 'Sync',               icon: 'devices', group: 'Your data' },
  { id: 'integrations', label: 'Integrations',       icon: 'layers',  group: 'Your data' },
  { id: 'appearance',   label: 'Appearance',         icon: 'palette', group: 'App' },
  { id: 'permissions',  label: 'Permissions',        icon: 'shield',  group: 'App', macOnly: true },
  { id: 'developer',    label: 'Developer',          icon: 'code',    group: 'App', devOnly: true },
  { id: 'about',        label: 'About',              icon: 'help',    group: 'App' },
];

export const SETTINGS_SECTION_ORDER: readonly SettingsSectionId[] =
  SETTINGS_SECTIONS.map((s) => s.id);

export function isSettingsSectionId(value: string): value is SettingsSectionId {
  return value === 'keys' || (SETTINGS_SECTION_ORDER as readonly string[]).includes(value);
}

/** The page an id opens. Providers used to be its own page, and links to it now open Models & providers. */
export function settingsPage(id: SettingsSectionId): SettingsSectionId {
  if (id === 'style' && isAndroid) return 'text';
  return id === 'keys' ? 'models' : id;
}

interface SettingsSectionGroup {
  group: string;
  items: SettingsSection[];
}

export function visibleSettingsSections(opts: {
  isMac: boolean;
  devMode: boolean;
  legacyMode?: boolean;
}): SettingsSectionGroup[] {
  const groups: SettingsSectionGroup[] = [];
  for (const section of SETTINGS_SECTIONS) {
    if (section.macOnly && !opts.isMac && !isAndroid) continue;
    if (section.devOnly && !opts.devMode) continue;
    if (section.legacyOnly && !opts.legacyMode) continue;
    if (section.desktopOnly && isAndroid) continue;
    const last = groups[groups.length - 1];
    if (last && last.group === section.group) last.items.push(section);
    else groups.push({ group: section.group, items: [section] });
  }
  return groups;
}
