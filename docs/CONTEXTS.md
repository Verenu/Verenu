# Contexts

Contexts are Verenu's main way to control what happens in different places. A context group connects a set of apps or websites with the tone, cleanup level, instructions, vocabulary, and snippets you want there.

For example, you might create:

- **Development** for your editor and terminal, with Off cleanup and technical vocabulary.
- **Writing** for your document apps, with Medium cleanup and a formal tone.
- **Support** for your help desk, with custom instructions for dates, names, and reply style.

## How context matching works

Verenu chooses one active context for each dictation:

1. If the foreground window matches a sub-app (an app plus a window-title rule), that sub-app's context wins.
2. Otherwise, if the active browser tab matches a context website, that website context wins.
3. Otherwise, if the foreground app matches a context app, that app context wins.
4. If nothing matches, Verenu uses **Everywhere**.

Website matching is more specific than app matching. A website target such as `mail.google.com` can therefore use a different context from the rest of the browser. Verenu reads the active tab's domain from the browser address bar. No browser extension is required.

In Ardia, this works on Linux. If Verenu cannot tell which tab you are in, it uses no website context. That happens in a private window, in a tab you renamed, in a page opened in Peek, while you type in the address bar, and when another tab has the same title or one that starts with it, such as "Inbox - Help" for "Inbox". Ardia from Flatpak, and Ardia on Windows and macOS, match by app only.

The app target is the executable name on Windows, the bundle identifier on macOS, or the desktop application ID/window class on Linux. On Linux, if no website or window-class target matches, Verenu also checks the captured app's executable basename. Context targets are normalized when saved. A website is normalized to its hostname, and Verenu checks that the domain exists before saving it.

## Sub-apps

A sub-app is a place inside an app, such as one Discord server, one Slack workspace, or one VS Code project. It is the app plus a rule on the window title: the title contains, starts with, or is exactly some text. Matching ignores letter case and extra spaces.

To capture one, focus the window and press **Ctrl+Alt+Shift+S** (**Cmd+Option+Shift+S** on macOS). Verenu opens a sheet with a suggested rule based on the current title, with unread counts and the app name already removed, and shows whether the rule matches that window. Name the sub-app, choose the context group it belongs to or leave that for later, and select **Create sub-app**. The sub-app is saved to your sub-app list.

You can also add a sub-app to a context group later. On the group's page, select **Add app or website** and pick it from the list. A sub-app belongs to one context group at a time. The list starts with sub-apps that are not in a group yet; search to find the others, and Verenu tells you which group a sub-app moves from. Remove one from a group with its chip's × and it returns to the list. Deleting a context group also returns its sub-apps to the list. Sub-apps only affect dictation while they are in a context group.

**Settings → Sub-apps** shows every sub-app with its app, rule, and context group, lets you remove sub-apps, and lets you change the capture shortcut. A shortcut needs Ctrl, Alt, or Super/Cmd plus a letter, number, or F1–F12.

When several sub-app rules match, the most specific wins: an exact title beats "starts with", which beats "contains", and a longer rule beats a shorter one. Only the rule you save is stored. The captured window title is shown once in the sheet and is not saved or logged. On macOS, reading window titles needs Accessibility permission.

Sub-apps sync between paired devices, whether or not they are in a context group, and are included in backups. On another device they are matched to the closest installed app, like app targets, and left out when no app matches.

## The Everywhere context

Every install has an **Everywhere** context. Its saved style, instructions,
vocabulary, and snippets apply to every dictation. When no app, website, or
sub-app target matches, Everywhere is also the selected context. A matching
group layers its own settings and content over Everywhere.

Everywhere cannot have app or website targets because it already covers every
dictation.

## Suggested groups

If you have never made a group, Home offers ready-made ones once you have dictated a little. It looks at your last 200 dictations on this device and needs at least five, with three or more in the same kind of place: email, code, chat, or notes. Once you have more than 60, a kind needs one in 20 of them. It offers only the kinds it found, and a group gets only the apps and websites you dictated into.

For each group, the card shows one sentence as Verenu writes it now and as the group would write it. Uncheck a group to leave it out, then select **Add**. **Undo** deletes the new groups again.

The card asks once. **No thanks** ends it on all of your synced devices, and so does leaving it unanswered for seven days. It does not appear when cleanup is off or set to Basic, when the legacy pages are on, or when you have made a group before, even if you deleted it. The same groups are always available as templates.

Verenu recognizes the kind of place from a built-in list of well-known apps and websites, such as Gmail, VS Code, and Slack. No AI is involved. An app that is not on the list, or that people use for anything, such as Word, gets no offer.

Your dictations are counted on your device, and the counts are not sent anywhere. Groups you add sync to your own paired devices like any other group, with their apps and websites. If you already made a group with the same name on another device, that one stays. The offer shows logos that come with Verenu and icons this device already has, and a globe for the rest.

## Create a context

1. Select **+** next to **Contexts** in the sidebar.
2. Optionally start from a template: **Email**, **Code**, **Chat**, or **Notes**. A template sets a tone, a cleanup level, and a few instructions, and picks matching apps you have installed.
3. Under **Use it in**, search your apps or type a website. If something already belongs to another group, Verenu names that group and moves the app or website when you create the new one.
4. Check the name. Verenu suggests one from the template or the first app. Names can be up to 30 characters.
5. Select **Create context group**. You can change everything later.

## What a group changes

The group's page compares the group with Everywhere, side by side, using the same example sentence for both. Changes are saved as you make them.

- **Cleanup** and **Tone** start at **Same as Everywhere**. Choose another value to override it.
- **Instructions** are added on top of the Everywhere instructions, which run first. The field accepts up to 300 characters and is sent to the cleanup model whenever the group is active.
- **Smart formatting** can follow Everywhere or be on or off for this group.
- **Paste in chunks** pastes long text in small pieces, for command line tools that drop a big paste.

Select **Use Everywhere** next to a value to remove the override.

For tone and cleanup, an explicit group value wins. An unset group value uses a
matching legacy App Mapping first, then Everywhere, then the app's normal
default. Clearing the group value restores that inheritance order. App mappings
remain useful as intentional per-app overrides.

## Add content to a context

Each context has two tabs:

- [Vocabulary](VOCABULARY.md) contains words and phrases Verenu should recognize or correct.
- [Snippets](SNIPPETS.md) contains spoken triggers that expand into saved text.

Everywhere vocabulary and snippets are inherited by every targeted group. A
group can add more entries. Vocabulary corrections for the same mistranscribed
variant can be customized in one group, including a different preferred term
for that variant; distinct variants add to the inherited ones. A shared vocabulary term keeps one canonical spelling, while its
correction patterns can differ by group. Clearing a local correction restores
the Everywhere pattern. Rename inherited terms in Everywhere; customizing them
inside a group only changes that group's correction patterns.

Auto-learn keeps its existing enable setting. New corrections belong to the
selected group; corrections learned in Everywhere are inherited by all groups
with the same local-override rules as manually saved vocabulary.

Snippet triggers are unique across the library, so a group can use an inherited
snippet or add a new trigger, but cannot redefine an inherited trigger just for
that group. Targets are not inherited: each dictation selects one group by
sub-app, website, app, then Everywhere fallback. A website match takes priority
over its browser app, and a matching sub-app takes priority over both.

When several snippets match, Everywhere snippet instructions run before group
snippet instructions.

You can assign the same local vocabulary entry or snippet to more than one
context. Use a row's menu and choose **Move to...** when you want to remove it
from the current context and place it in another one.

Deleting a context removes its app and website targets. Its vocabulary and
snippets are returned to Everywhere so they are not orphaned. Context-specific
AutoLearn correction mappings follow the same move; transient AutoLearn
candidate and pending evidence is discarded because it cannot safely be
re-attributed to Everywhere.

## Change an existing context

Select a context in the sidebar and use its context menu to edit, pin, or delete it. The pencil next to the group's name changes its name, icon, and color. The context page shows its targets, word and dictation counts, vocabulary, and snippets.

To move an app or website to another context, add it to the new context. Each executable and each hostname can belong to only one targeted context at a time. Assigning an existing target elsewhere moves that target.

## When to use the old pages

The standalone App Mappings, Dictionary, and Snippets pages are legacy compatibility pages. They are hidden by default under **Settings -> General -> Legacy pages**. Use Contexts for new setup and for managing existing content by location.

## Related docs

<p align="center">
  <a href="VOCABULARY.md"><img alt="Vocabulary" src="https://img.shields.io/badge/Vocabulary-Guide-a3352b"></a>
  <a href="SNIPPETS.md"><img alt="Snippets" src="https://img.shields.io/badge/Snippets-Guide-c44632"></a>
  <a href="CLEANUP_LEVELS.md"><img alt="Cleanup Levels" src="https://img.shields.io/badge/Cleanup-Levels-7e7266"></a>
  <a href="PRIVACY_SUMMARY.md"><img alt="Privacy Summary" src="https://img.shields.io/badge/Privacy-Summary-2b2422"></a>
</p>
