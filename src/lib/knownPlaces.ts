/** The kinds of place a ready-made group is for. Also the ids of the context templates. */
export type PlaceKind = 'email' | 'code' | 'chat' | 'notes';
export type KnownPlace = { kind: PlaceKind; label: string };

/**
 * Apps and websites that are clearly for one kind of writing, by what people call them. Each has to
 * match whole: a near match, such as "Notion Calendar" or "Clock Signal", is a different app. One
 * that is missing here only means no offer, while a wrong one changes how someone's text is written.
 * So what serves many purposes, such as Word, a plain text editor, or ChatGPT, stays out.
 *
 * An app is known by what the device reports: a program name on Windows (`olk.exe`), the name of
 * the app on a Mac (`mail.app`), a window class on Linux (`org.gnome.geary`), a package on Android.
 * The ending is only written out where a name is too common to mean the same everywhere.
 */
const APPS: Record<PlaceKind, Record<string, string>> = {
  email: {
    Gmail: 'com.google.android.gm|gmail|gmail desktop',
    Outlook: 'outlook|microsoft outlook|olk|com.microsoft.office.outlook',
    Mail: 'mail.app|hxoutlook.exe|com.samsung.android.email.provider|io.elementary.mail',
    Thunderbird: 'thunderbird|thunderbird daily|thunderbird esr|org.mozilla.thunderbird|net.thunderbird.android|net.thunderbird.android.beta',
    'Proton Mail': 'proton mail|me.proton.mail|ch.protonmail.android|com.github.vladimiry.electronmail|electron mail',
    'Tuta Mail': 'tuta mail|tutanota desktop|com.tutanota.tutanota|de.tutao.tutanota',
    'Yahoo Mail': 'com.yahoo.mobile.client.android.mail',
    Fastmail: 'fastmail|com.fastmail.fastmail|com.fastmail.app',
    'Zoho Mail': 'zoho mail desktop|zoho mail|com.zoho.mail',
    'Notion Mail': 'notion mail',
    HEY: 'hey.app|hey.exe|com.basecamp.hey',
    Spark: 'spark.app|spark desktop|spark mail|com.readdle.spark',
    Superhuman: 'superhuman|com.superhuman.mail',
    Shortwave: 'shortwave.app|shortwave.exe',
    Missive: 'missive',
    Mimestream: 'mimestream',
    Airmail: 'airmail',
    MailMate: 'mailmate',
    Mailspring: 'mailspring|com.getmailspring.mailspring',
    Mailbird: 'mailbird',
    'eM Client': 'mailclient.exe|em client',
    'The Bat!': 'thebat.exe',
    Foxmail: 'foxmail',
    Geary: 'geary|org.gnome.geary',
    Evolution: 'evolution|org.gnome.evolution',
    KMail: 'kmail|kmail2|org.kde.kmail2|kontact|org.kde.kontact',
    'Claws Mail': 'claws mail|org.claws_mail.claws-mail',
    'K-9 Mail': 'com.fsck.k9',
    FairEmail: 'eu.faircode.email',
  },
  code: {
    'VS Code': 'code|visual studio code|code oss|com.visualstudio.code|com.visualstudio.code-oss',
    VSCodium: 'codium|vscodium|com.vscodium.codium|com.vscodium.codium-insiders',
    'Visual Studio': 'devenv.exe',
    Cursor: 'cursor',
    Windsurf: 'windsurf',
    Zed: 'zed|dev.zed.zed|dev.zed.zed-preview|dev.zed.zed-nightly',
    'T3 Code': 't3 code|t3code|com.t3tools.t3code',
    Codex: 'codex|com.openai.codex',
    OpenCode: 'opencode|ai.opencode.opencode|ai.opencode.desktop',
    Conductor: 'conductor.app',
    Antigravity: 'antigravity|antigravity ide',
    Kiro: 'kiro',
    Trae: 'trae|trae cn',
    'IntelliJ IDEA': 'intellij idea|idea|com.jetbrains.intellij-idea-community|com.jetbrains.intellij-idea-ultimate',
    WebStorm: 'webstorm|com.jetbrains.webstorm',
    PyCharm: 'pycharm|pycharm edu|com.jetbrains.pycharm-community|com.jetbrains.pycharm-professional',
    PhpStorm: 'phpstorm|com.jetbrains.phpstorm',
    GoLand: 'goland|com.jetbrains.goland',
    CLion: 'clion|com.jetbrains.clion',
    RubyMine: 'rubymine|com.jetbrains.rubymine',
    RustRover: 'rustrover|com.jetbrains.rustrover',
    Rider: 'rider.app|rider64.exe|jetbrains-rider|com.jetbrains.rider',
    DataGrip: 'datagrip|com.jetbrains.datagrip',
    DataSpell: 'dataspell|com.jetbrains.dataspell',
    'Android Studio': 'android studio|studio64.exe|jetbrains-studio|com.google.androidstudio',
    Xcode: 'xcode',
    Nova: 'nova.app',
    BBEdit: 'bbedit',
    'Sublime Text': 'sublime text|com.sublimehq.sublimetext',
    'Notepad++': 'notepad++',
    Kate: 'kate.app|kate|org.kde.kate',
    KDevelop: 'kdevelop|org.kde.kdevelop',
    Builder: 'org.gnome.builder',
    Lapce: 'lapce|dev.lapce.lapce',
    Neovide: 'neovide|dev.neovide.neovide',
    Vim: 'gvim|macvim|vimr',
    Emacs: 'emacs|org.gnu.emacs',
    Eclipse: 'eclipse|org.eclipse.java',
    'Arduino IDE': 'arduino ide|cc.arduino.ide2|cc.arduino.arduinoide',
    RStudio: 'rstudio',
    Positron: 'positron',
    'GitHub Desktop': 'githubdesktop|github desktop|io.github.shiftey.desktop',
    GitKraken: 'gitkraken|com.axosoft.gitkraken',
    Sourcetree: 'sourcetree',
    GitHub: 'com.github.android',
    Terminal: 'terminal.app|windowsterminal|gnome-terminal-server|org.gnome.terminal|org.gnome.console|kgx|xfce4-terminal|io.elementary.terminal|com.system76.cosmicterm|xterm',
    PowerShell: 'powershell.exe|pwsh.exe',
    'Command Prompt': 'cmd.exe',
    iTerm: 'iterm|iterm2',
    Ghostty: 'ghostty|com.mitchellh.ghostty',
    Alacritty: 'alacritty|org.alacritty.alacritty',
    kitty: 'kitty',
    WezTerm: 'wezterm|wezterm gui|org.wezfurlong.wezterm',
    Warp: 'warp.app|warp.exe|dev.warp.warp',
    Konsole: 'konsole|org.kde.konsole',
    Ptyxis: 'app.devsuite.ptyxis|org.gnome.ptyxis',
    foot: 'foot|footclient',
    Tilix: 'tilix|com.gexperts.tilix',
    Terminator: 'terminator',
    Hyper: 'hyper.app|hyper.exe',
    Tabby: 'tabby.app|tabby.exe',
    Termius: 'termius|com.termius.termius|com.server.auditor.ssh.client',
    Termux: 'com.termux',
  },
  chat: {
    Slack: 'slack|com.slack|com.slack.slack',
    Discord: 'discord|discordcanary|discordptb|discord development|com.discord|com.discordapp.discord|vesktop|dev.vencord.vesktop|legcord|app.legcord.legcord',
    Teams: 'ms teams|teams|microsoft teams|teams for linux|com.microsoft.teams|com.github.ismaelmartinez.teams_for_linux',
    WhatsApp: 'whatsapp|whatsapp.root.exe|com.whatsapp|com.whatsapp.w4b|com.ktechpit.whatsie|zapzap|com.rtosta.zapzap',
    Telegram: 'telegram|telegram a|telegram desktop|org.telegram.desktop|org.telegram.messenger|org.telegram.messenger.web',
    Signal: 'signal|org.signal.signal|org.thoughtcrime.securesms',
    Messages: 'messages.app|com.samsung.android.messaging',
    'Google Messages': 'com.google.android.apps.messaging|android messages',
    Messenger: 'messenger.app|messenger.exe|com.facebook.orca',
    LINE: 'line.app|line.exe|jp.naver.line.android',
    Viber: 'viber|viberpc|com.viber.viber|com.viber.voip',
    WeChat: 'wechat|weixin|com.tencent.mm|com.tencent.wechat',
    KakaoTalk: 'kakaotalk|com.kakao.talk',
    Threema: 'threema|threema work|ch.threema.app|ch.threema.threema-desktop|ch.threema.threema-work-desktop',
    Element: 'element|im.riot.riot|im.vector.app|io.element.android.x',
    Fractal: 'fractal|org.gnome.fractal',
    nheko: 'nheko|im.nheko.nheko',
    Beeper: 'beeper|beeper desktop|beepertexts|com.beeper.android',
    Texts: 'texts.app|texts.exe',
    Zulip: 'zulip|org.zulip.zulip',
    Mattermost: 'mattermost|mattermost desktop|com.mattermost.desktop|com.mattermost.rn|com.mattermost.rnbeta',
    'Rocket.Chat': 'rocket.chat|chat.rocket.rocketchat|chat.rocket.android',
    'Google Chat': 'google chat|com.google.android.apps.dynamite',
  },
  notes: {
    Obsidian: 'obsidian|md.obsidian|md.obsidian.obsidian',
    Notion: 'notion|notion enhanced|notion.id|com.notion.app.desktop.notion',
    'Apple Notes': 'notes.app',
    'Samsung Notes': 'com.samsung.android.app.notes',
    'Google Keep': 'com.google.android.keep',
    OneNote: 'onenote|microsoft onenote|onenoteim|com.microsoft.office.onenote',
    Evernote: 'evernote|com.evernote',
    Logseq: 'logseq|logseq og|com.logseq.logseq|com.logseq.app',
    Joplin: 'joplin|@joplin/app-desktop|@joplinapp-desktop|net.cozic.joplin|net.cozic.joplin_desktop',
    Bear: 'bear.app',
    Craft: 'craft.app|craft.exe',
    Anytype: 'anytype|io.anytype.anytype|io.anytype.app',
    Capacities: 'capacities',
    Heptabase: 'heptabase',
    Reflect: 'reflect.app|reflect.exe',
    Roam: 'roam research',
    RemNote: 'remnote',
    Simplenote: 'simplenote|com.simplenote.simplenote|com.automattic.simplenote',
    'Standard Notes': 'standard notes|org.standardnotes.standardnotes|com.standardnotes',
    Notesnook: 'notesnook|com.notesnook.notesnook|com.streetwriters.notesnook',
    UpNote: 'upnote|com.getupnote.android',
    Trilium: 'trilium notes|trilium',
    Notes: 'org.gnome.notes|org.fossify.notes',
  },
};

/** Websites, without `www.`. A star takes every name before it, such as a team's own address. */
const SITES: Record<PlaceKind, Record<string, string>> = {
  email: {
    Gmail: 'mail.google.com',
    Outlook: 'outlook.office.com|outlook.office365.com|outlook.live.com|outlook.cloud.microsoft',
    'Proton Mail': 'mail.proton.me',
    'Tuta Mail': 'app.tuta.com|mail.tutanota.com',
    'Yahoo Mail': 'mail.yahoo.com',
    'AOL Mail': 'mail.aol.com',
    Fastmail: 'app.fastmail.com',
    'Zoho Mail': 'mail.zoho.com|mail.zoho.eu|mail.zoho.in',
    HEY: 'app.hey.com',
    Superhuman: 'mail.superhuman.com',
    Shortwave: 'app.shortwave.com',
    Missive: 'mail.missiveapp.com',
    'Notion Mail': 'mail.notion.so',
  },
  code: {
    GitHub: 'github.com|gist.github.com|*.github.dev',
    GitLab: 'gitlab.com',
    Bitbucket: 'bitbucket.org',
    Codeberg: 'codeberg.org',
    'Azure DevOps': 'dev.azure.com',
    'VS Code': 'vscode.dev|insiders.vscode.dev',
    CodeSandbox: 'codesandbox.io',
    StackBlitz: 'stackblitz.com',
    Replit: 'replit.com',
    Colab: 'colab.research.google.com',
  },
  chat: {
    Slack: 'app.slack.com|*.slack.com',
    Discord: 'discord.com|ptb.discord.com|canary.discord.com',
    WhatsApp: 'web.whatsapp.com',
    Telegram: 'web.telegram.org',
    Teams: 'teams.microsoft.com|teams.cloud.microsoft|teams.live.com',
    Messenger: 'messenger.com',
    'Google Messages': 'messages.google.com',
    'Google Chat': 'chat.google.com',
    Element: 'app.element.io',
    Zulip: '*.zulipchat.com',
  },
  notes: {
    Notion: 'notion.so|app.notion.com',
    'Google Keep': 'keep.google.com',
    OneNote: 'onenote.com',
    Evernote: 'evernote.com',
    'Standard Notes': 'app.standardnotes.com',
    Roam: 'roamresearch.com',
    Workflowy: 'workflowy.com',
  },
};

/** Their websites share the address, but nobody writes messages there. */
const NOT_SITES = new Set(['api.slack.com', 'status.slack.com', 'docs.slack.com']);

function index(source: typeof APPS): Map<string, KnownPlace> {
  return new Map(Object.entries(source).flatMap(([kind, labels]) => Object.entries(labels)
    .flatMap(([label, names]) => names.split('|').map((name) => [name, { kind: kind as PlaceKind, label }] as const))));
}
const apps = index(APPS);
const sites = index(SITES);

/** An edition of an app is still that app: "IntelliJ IDEA CE", "Discord Canary", "T3 Code (Nightly)". */
const EDITION = / (?:\d[\d.]*|beta|alpha|nightly|insiders?|preview|canary|ptb|dev|stable|eap|ce|oss|community|ultimate|professional)$/;

function plainName(exe: string): string {
  let name = exe.replace(/\.(exe|app)$/, '').replace(/\(.*?\)/g, ' ').replace(/^jetbrains-/, '').replace(/[\s_-]+/g, ' ').trim()
    // Windows programs often say which build they are: `idea64.exe`.
    .replace(/([a-z])64$/, '$1');
  for (let shorter = name.replace(EDITION, ''); shorter !== name; shorter = name.replace(EDITION, '')) name = shorter;
  return name;
}

/** The site inside the window class of a web app on Linux, such as `chrome-mail.google.com__-default`. */
const WEB_APP = /^(?:chrome|chromium|brave|msedge|vivaldi)-([a-z0-9.-]+\.[a-z]{2,})__/;

export function knownApp(executable: string): KnownPlace | null {
  const exe = executable.trim().toLowerCase();
  const webApp = WEB_APP.exec(exe);
  if (webApp) return knownSite(webApp[1]);
  return apps.get(exe) ?? apps.get(plainName(exe)) ?? null;
}

export function knownSite(domain: string): KnownPlace | null {
  const host = domain.trim().toLowerCase().replace(/^www\./, '');
  if (NOT_SITES.has(host)) return null;
  return sites.get(host) ?? sites.get(host.replace(/^[^.]+/, '*')) ?? null;
}
