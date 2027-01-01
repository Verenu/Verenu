import { expect, it } from 'vitest';
import { knownApp, knownSite } from './knownPlaces';

const names = (text: string) => text.split(',').map((name) => name.trim()).filter(Boolean);

/** What devices really report: programs on Windows, app names on a Mac, window classes on Linux, and Android packages. */
const APPS = {
  email: `outlook.exe, olk.exe, hxoutlook.exe, thunderbird.exe, mailbird.exe, mailclient.exe, foxmail.exe, proton mail.exe,
    mail.app, microsoft outlook.app, airmail.app, mimestream.app, superhuman.app, spark desktop.app, notion mail.app, gmail.app, hey.app, thunderbird beta.app, tuta mail.app,
    thunderbird, org.mozilla.thunderbird, geary, org.gnome.geary, evolution, org.gnome.evolution, org.kde.kmail2, com.getmailspring.mailspring, chrome-mail.google.com__-default, chrome-app.hey.com__-default,
    com.google.android.gm, com.microsoft.office.outlook, com.samsung.android.email.provider, ch.protonmail.android, com.fsck.k9, net.thunderbird.android, com.readdle.spark, com.yahoo.mobile.client.android.mail`,
  code: `code.exe, code - insiders.exe, cursor.exe, windsurf.exe, zed.exe, devenv.exe, idea64.exe, pycharm64.exe, webstorm64.exe, rider64.exe, clion64.exe, goland64.exe, phpstorm64.exe, rustrover64.exe, studio64.exe, sublime_text.exe, notepad++.exe, windowsterminal.exe, powershell.exe, pwsh.exe, cmd.exe, wezterm-gui.exe, githubdesktop.exe, t3 code (alpha).exe, codex.exe,
    visual studio code.app, visual studio code - insiders.app, cursor.app, xcode.app, intellij idea ce.app, intellij idea ultimate.app, pycharm professional.app, clion 2026.3 eap.app, android studio.app, terminal.app, iterm2.app, warp.app, ghostty.app, nova.app, t3 code (nightly).app, zed preview.app, rider.app,
    code, code-oss, codium, cursor, dev.zed.zed, jetbrains-idea, jetbrains-idea-ce, jetbrains-studio, jetbrains-rider, com.visualstudio.code, sublime_text, com.t3tools.t3code, t3code, alacritty, kitty, foot, com.mitchellh.ghostty, org.wezfurlong.wezterm, org.kde.konsole, gnome-terminal-server, org.gnome.ptyxis, xfce4-terminal, emacs, neovide, chrome-github.com__-default,
    com.termux, com.github.android`,
  chat: `slack.exe, discord.exe, discordcanary.exe, ms-teams.exe, teams.exe, whatsapp.exe, whatsapp.root.exe, telegram.exe, signal.exe, line.exe, wechat.exe, weixin.exe, viber.exe, element.exe, messenger.exe, beeper.exe,
    slack.app, discord.app, discord canary.app, microsoft teams.app, whatsapp.app, telegram.app, signal.app, messages.app, messenger.app, element nightly.app, zulip.app, texts.app,
    slack, com.slack.slack, discord, com.discordapp.discord, vesktop, teams-for-linux, org.telegram.desktop, signal, org.signal.signal, element, io.element.android.x, org.gnome.fractal, chrome-web.whatsapp.com__-default, chrome-discord.com__channels_@me-default,
    com.slack, com.discord, com.microsoft.teams, com.whatsapp, com.whatsapp.w4b, org.telegram.messenger, org.thoughtcrime.securesms, com.google.android.apps.messaging, com.samsung.android.messaging, com.facebook.orca`,
  notes: `obsidian.exe, notion.exe, onenote.exe, onenoteim.exe, evernote.exe, logseq.exe, joplin.exe, anytype.exe,
    obsidian.app, notion.app, notes.app, microsoft onenote.app, bear.app, craft.app, evernote.app, capacities.app, standard notes.app,
    obsidian, md.obsidian.obsidian, logseq, net.cozic.joplin_desktop, org.gnome.notes, chrome-keep.google.com__-default,
    md.obsidian, notion.id, com.google.android.keep, com.samsung.android.app.notes, com.microsoft.office.onenote, com.evernote`,
};

/** Apps with a familiar word in their name that are something else, and apps people use for anything. */
const OTHER_APPS = `notion calendar.app, clock signal.app, platinum notes 10.app, proton mail bridge.app, copilot for xcode.app, minecraft.exe, craft agents.app, mail assistant.app, tunnelbear.app, netnewswire.app, vimcal.app, lineage2.exe,
  notes.exe, mail.exe, spark.exe, notepad.exe, explorer.exe, winword.exe, excel.exe, powerpnt.exe, chatgpt.exe, claude.exe, steam.exe, photoshop.exe, spotify.exe, acrobat.exe, zoom.exe, qr code scanner.exe, teamspeak.exe, teamviewer.exe, codecpack.exe, postman.exe,
  microsoft word.app, pages.app, safari.app, finder.app, preview.app, reminders.app, calendar.app, chatgpt.app, claude.app, things3.app, textedit.app, facetime.app, warppreview.app,
  app.drey.warp, com.github.flxzt.rnote, io.github.alescdb.mailviewer, org.gnome.texteditor, org.gnome.nautilus, libreoffice-writer, firefox, google-chrome, chrome-youtube.com__-default, chrome-chatgpt.com__-default, com.mojang.minecraft,
  com.android.chrome, com.google.android.calendar, com.google.android.apps.docs.editors.docs, com.instagram.android, com.gmail.blandilyte.silverdict, code.name.monkey.retromusic, zed.rainxch.githubstore, com.avizitrx.sunrise.signal, com.ubercab.driver, constructor, __proto__`;

const SITES = {
  email: 'mail.google.com, outlook.office.com, outlook.live.com, outlook.cloud.microsoft, mail.proton.me, mail.yahoo.com, app.fastmail.com, app.hey.com, mail.notion.so',
  code: 'github.com, www.github.com, gist.github.com, turbo-space-fiesta.github.dev, gitlab.com, bitbucket.org, vscode.dev, stackblitz.com',
  chat: 'app.slack.com, example-team.slack.com, discord.com, web.whatsapp.com, web.telegram.org, teams.microsoft.com, www.messenger.com, messages.google.com, chat.google.com',
  notes: 'www.notion.so, notion.so, keep.google.com, www.onenote.com',
};
const OTHER_SITES = `google.com, docs.google.com, calendar.google.com, www.google.com, gmail.com.example.test, mail.google.com.example.test, notgithub.com, docs.github.com, api.slack.com, slack.com, www.slack.com, discord.gg,
  outlook.example.test, office.com, chatgpt.com, claude.ai, x.com, www.linkedin.com, www.reddit.com, example-team.notion.site, constructor, localhost`;

it.each(Object.entries(APPS))('knows apps for %s', (kind, list) => {
  for (const name of names(list)) expect(knownApp(name)?.kind, name).toBe(kind);
});
it.each(Object.entries(SITES))('knows websites for %s', (kind, list) => {
  for (const name of names(list)) expect(knownSite(name)?.kind, name).toBe(kind);
});
it('leaves everything else alone', () => {
  for (const name of names(OTHER_APPS)) expect(knownApp(name), name).toBeNull();
  for (const name of names(OTHER_SITES)) expect(knownSite(name), name).toBeNull();
});
it('calls them what people do', () => {
  expect([knownApp('code')?.label, knownApp('olk.exe')?.label, knownSite('mail.google.com')?.label]).toEqual(['VS Code', 'Outlook', 'Gmail']);
});
