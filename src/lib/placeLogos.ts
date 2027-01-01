import discord from '../assets/places/discord.svg';
import gitlab from '../assets/places/gitlab.svg';
import gmail from '../assets/places/gmail.svg';
import notion from '../assets/places/notion.svg';
import outlook from '../assets/places/outlook.svg';
import proton from '../assets/places/protonmail.svg';
import slack from '../assets/places/slack.svg';
import teams from '../assets/places/teams.svg';
import telegram from '../assets/places/telegram.svg';
import vscode from '../assets/places/vscode.svg';
import whatsapp from '../assets/places/whatsapp.svg';
import githubDark from '../assets/integrations/github-dark.svg';
import github from '../assets/integrations/github-light.svg';
import { knownApp, knownSite, type KnownPlace } from './knownPlaces';

export type PlaceLogo = { light: string; dark: string };

/** Official marks from svgl.app, kept as they are, by the labels in `knownPlaces.ts`. */
const LOGOS = new Map<string, PlaceLogo>([
  ['GitHub', { light: github, dark: githubDark }],
  ...Object.entries({
    Gmail: gmail, Outlook: outlook, 'Proton Mail': proton, GitLab: gitlab, 'VS Code': vscode, Slack: slack,
    Discord: discord, WhatsApp: whatsapp, Telegram: telegram, Teams: teams, Notion: notion,
  }).map(([label, url]): [string, PlaceLogo] => [label, { light: url, dark: url }]),
]);

const logoOf = (place: KnownPlace | null): PlaceLogo | null => (place && LOGOS.get(place.label)) ?? null;
/** The logo of a website people know. A favicon is often another mark, such as a plain G for Gmail. */
export const siteLogo = (domain: string): PlaceLogo | null => logoOf(knownSite(domain));
/** For when this device has no icon of the app itself. */
export const appLogo = (executable: string): PlaceLogo | null => logoOf(knownApp(executable));
