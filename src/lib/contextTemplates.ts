import type { InstalledApp } from './appMappings';
import type { ToneId } from './settings';
import type { AiCleanup } from './styleExamples';

export type ContextTemplate = {
  id: string;
  name: string;
  icon: 'pencil' | 'code' | 'chat' | 'book';
  tone: ToneId;
  cleanup: AiCleanup;
  /** One rule per line. Each line becomes a rule of its own for the cleanup model. */
  instructions: string;
  /** Installed apps this is usually for. */
  apps: RegExp;
  sites: string[];
};

export const CONTEXT_TEMPLATES: ContextTemplate[] = [
  {
    id: 'email', name: 'Email', icon: 'pencil', tone: 'formal', cleanup: 'medium',
    instructions: [
      'Put a spoken greeting on its own line, and a spoken sign-off and name on their own lines at the end.',
      'Start a new paragraph when the topic changes.',
      'Do not add a greeting, sign-off, or subject line that was not spoken.',
    ].join('\n'),
    apps: /\b(thunderbird|outlook|mail|gmail|airmail|mailspring|geary|evolution|superhuman)\b/i,
    sites: ['mail.google.com', 'outlook.office.com', 'mail.proton.me'],
  },
  {
    id: 'code', name: 'Code', icon: 'code', tone: 'casual', cleanup: 'light',
    instructions: [
      'Write spoken code names, file names, paths, commands, and flags in code form, such as getUser for "get user" and useAuth.ts for "use auth dot ts".',
      'Keep technical terms and error messages word for word.',
      'Do not add backticks, code blocks, or code that was not spoken.',
    ].join('\n'),
    apps: /\b(visual studio|vs ?code|code|cursor|windsurf|zed|intellij|webstorm|pycharm|rider|xcode|android studio|sublime text|neovide|terminal|ghostty|alacritty|kitty|iterm2?)\b/i,
    sites: ['github.com', 'gitlab.com'],
  },
  {
    id: 'chat', name: 'Chat', icon: 'chat', tone: 'very_casual', cleanup: 'light',
    instructions: [
      'Keep it as one short message, without paragraphs or lists unless they were dictated.',
      'Do not end the message with a period.',
      'Keep slang and jokes as spoken.',
    ].join('\n'),
    apps: /\b(slack|discord|teams|telegram|signal|whatsapp|messages|element|zulip|mattermost)\b/i,
    sites: ['app.slack.com', 'discord.com', 'web.whatsapp.com'],
  },
  {
    id: 'notes', name: 'Notes', icon: 'book', tone: 'casual', cleanup: 'medium',
    instructions: [
      'Write separate points as a bulleted list, with each point on its own line starting with a hyphen.',
      'Keep a single thought as plain text, without a bullet.',
      'Do not add headings that were not spoken.',
    ].join('\n'),
    apps: /\b(obsidian|notion|notes|onenote|logseq|joplin|evernote|bear|craft)\b/i,
    sites: ['www.notion.so', 'keep.google.com'],
  },
];

const APP_LIMIT = 6;

export function templateApps(template: ContextTemplate, installed: InstalledApp[]): InstalledApp[] {
  return installed.filter((app) => template.apps.test(app.name)).slice(0, APP_LIMIT);
}

/** A free name, since two groups cannot share one. */
export function freeContextName(wanted: string, taken: string[], limit: number): string {
  const used = new Set(taken.map((name) => name.trim().toLowerCase()));
  const clip = (value: string, room: number) => Array.from(value.trim()).slice(0, room).join('').trim();
  const base = clip(wanted, limit);
  if (!used.has(base.toLowerCase())) return base;
  for (let n = 2; ; n++) {
    const next = `${clip(wanted, limit - String(n).length - 1)} ${n}`;
    if (!used.has(next.toLowerCase())) return next;
  }
}
