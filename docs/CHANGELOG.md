# Changelog

Notable project changes are recorded here. GitHub Release pages remain the source for full release descriptions, installer assets, VirusTotal links, and platform-specific download notes.

## Unreleased

- **Sign in with GitHub** to count private contributions in Insights. It is optional, and entering your username works as before. Verenu gets read-only access to your profile information and cannot see your code. The login stays in the password store of your device, and the private counts are not sent to your paired devices, so private work only shows where you sign in. Find it under **Settings → Integrations → GitHub**.
- On Windows, Verenu no longer quits at launch on a PC without Microsoft's Windows App Runtime. The title bar now uses the files that come with Verenu, so nothing else has to be installed. If they are damaged, Verenu opens with the standard Windows title bar.
- Setup can now set up everything on your device. With on-device speech, it also offers the AI model that cleans up your text, shows its size, and picks one that fits your memory. You can use Verenu while it downloads, skip it, or stop it. If the download fails, setup says why, and a restart continues it.
- Setup offers every built-in service: xAI, OpenRouter, and AssemblyAI are now there next to Groq, Gemini, and OpenAI. Paste a key, and setup finds the service it belongs to when the key says so.
- Setup checks a pasted key before saving it, like Settings does. A key the service refuses no longer replaces one that works.
- Setup shows the rule behind each cleanup level, word for word as the AI gets it.
- Setup ends with how to start a dictation. On a computer, it also lets you turn on "okay, send it" and points to **Settings → Integrations**.
- If your on-device cleanup model is missing, for example while it downloads, English dictation now gets the built-in basic cleanup. Before, only some filler words were removed.
- **Settings > Integrations** has a prompt for your coding agent. Copy it into Claude Code, Codex or another agent, and it suggests context groups for the apps you use and sets up the ones you pick. On a computer without Verenu, it installs Verenu first.
- **Verenu for Browsers** has its own row in **Settings > Integrations**, with an install guide and whether it has access to Verenu. The extension lets you dictate with a website's own microphone button. It is in beta and not in the Chrome Web Store yet.
- Agents that set up context groups ask for every permission they need at once. Before, Verenu refused to add apps and websites to a new group unless you had also allowed deleting entries.
- On a phone, **Cancel** sits beside the username box when you connect GitHub, with **Connect GitHub** across the full row below. **Add term** and **New snippet** on the older pages fill their row too.
- Setup can now add your other devices. Near the end, it shows what a second device is for, finds one nearby, or helps you get Verenu there with a QR code, and pairs the two without leaving setup. **Just this one** skips it in one click. Other devices can find this one while that step is open, just as with **Settings > Sync**.
- If you use Verenu on one device, Home offers to add another in place of the shortcut banner. Closing the card or pairing a device removes it for good.
- A device you pair while setting it up takes the language, cleanup, and tone of the device you already use. Before, the first answers in setup were newer and replaced them there too.
- Home offers ready-made context groups after your first few dictations. If you dictate email and code, it offers **Email** and **Code**, shows how each one would change a sentence, and adds them with one click for just the apps and websites you used. **Undo** takes them away again, and **No thanks** ends the offer for good. You never see it if you already made a group. It recognizes well-known apps and websites from a built-in list, without AI. Your dictations are counted on your device. The groups you add sync to your paired devices like any other group.
- Gmail, Outlook, Slack, GitHub, and other well-known websites show their real logos in history, insights, and context groups.
- Templates for new context groups pick fitting apps more precisely. **Notes** no longer suggests Notion Calendar, for example, and **Code** knows many more editors and terminals.
- The **Email**, **Code**, **Chat**, and **Notes** templates for new context groups come with better instructions, such as a greeting on its own line in emails and `useAuth.ts` instead of "use auth dot ts" in code. Groups you already have do not change.
- Context groups for websites now work in Ardia on Linux, without an extension. Verenu reads the website's name when a dictation starts, and nothing from private windows. If it is not sure which tab you are in, for example because two tabs have the same title, it uses the group for the app instead.
- Apps that run inside Ardia can now reach Verenu, like those in Chrome, Chromium, Brave, Edge and Vivaldi. Add the app's ID under **Settings → Integrations → Browser apps**. Verenu finds Ardia's own profile folder.
- When you dictate in a browser or another app, the pill names the site or app for a moment at the start and then folds back to its normal size. Before, a white label stayed on it for the whole recording. Point at the pill to see the name again.
- Devices stay paired when Verenu updates. Before, if the system did not hand out this device's sync key, for example because the macOS Keychain was locked or asked again after an update, Verenu made a new key and every paired device refused it from then on. Now it keeps the key, tells you what to do, and starts syncing once it can read it. A wrong clock no longer replaces the key either.
- If two devices no longer recognize each other, both show **Pair again**. It keeps everything already synced, and you no longer have to remove the device first.
- Paired devices find the fastest way to each other. Pair them once, nearby or through Tailscale, and they tell each other their other addresses over the encrypted link. They use your local network at home and Tailscale when you are out, and change over within seconds. You no longer have to copy connection details back to the first device, and **Settings > Sync** shows the network in use. Both devices need this version.
- Other devices on your network only see this one while **Settings > Sync** is open. Before, Verenu showed its name and Tailscale address all the time, also on your phone. To pair, open that page on both devices. It also applies to Tailscale details. A code that is already on the screen keeps working when you leave the page.
- Paired devices find each other again when both got new addresses, for example from a new router. Verenu sends a small packet to the local network that only your other device can read. Both devices need this version.
- Link two devices through one they both know, without a code. If your laptop and your phone are both paired with your PC, **Settings > Sync** on the laptop offers the phone. Choose **Link** there and then on the phone. The three do not have to be on at the same time, and a request ends after seven days. The PC vouches for both devices, and they sync directly from then on, also without it. The history they already share is not sent again. All three devices need this version.
- Your all-time words are the same number on every synced device. Before, a device that corrected its own count left the old, higher number on the others for good. They now correct themselves with the next sync. Until a device has this version, it keeps showing its old number.
- Deleting a dictation takes its words off the total, on every device and wherever you dictated it. Home shows a small minus and counts down. History that Verenu cleans up by itself still counts.
- Pairing two devices that already have the same history, for example after removing one, only sends what is missing. Both devices need this version.
- A device that sends too much, or a stranger on your network, can no longer slow down sync or dictation. Verenu limits how often each device and address may ask for something, and a paired device that overdoes it only has to wait. After five wrong pairing codes, there is one more try every five minutes.
- When a device has much more to sync than normal, for example after weeks offline or for a first pairing with a long history, **Settings > Sync** shows how far it is on both devices. One notification tells you when it starts, unless you have Verenu in front of you. If the connection drops or Verenu restarts, it goes on where it was. If the other device has an older version, the bar shows what has arrived but no percent.
- Devices get better names by themselves: the computer name on a Mac, the device name or model on Android, and no more "localhost" or `.local`. Your paired devices show the new name too. A name you typed stays. Two devices with the same name get a few characters to tell them apart.
- **Settings > Sync** says why a sync failed and how to fix it, such as a firewall, the Local Network permission on a Mac, a needed update, or full storage. A device that is asleep or off is shown as offline, not as an error.
- Silencing your other devices while you dictate now has two switches in **Settings > Sync**: **Silence my other devices while I dictate**, and **Let my other devices silence this one**. Before, one switch did both without saying so. Both are on after you pair a new device, and the message about the new pair lets you turn them off. If you already use Verenu, both keep what you had. A device that does not allow it says so on its row.
- A silenced device now pauses its music and videos instead of only muting them, so you miss nothing. It resumes only what Verenu paused, and leaves alone what you started, paused, or stopped yourself meanwhile. Games and calls are never paused. They are muted, except that a call on Android keeps its sound. Pick **Only mute** under **When silenced** to go back. A Mac only mutes, because macOS does not let one app pause another.
- A silenced device now says so. While another device keeps it quiet, a small speaker mark sits where the pill is. Point at it to see who asked, such as "Fold requested mute". Click it to get the sound back at once, and it stays on for the rest of that dictation. The next one mutes again. On a phone, the pill says "Muted by Laptop" for two seconds and then folds to the mark, or shows it beside the microphone while the keyboard is up. Tap it to unmute. A dictation you start here always comes first. Only the silenced device needs this version.
- Fixed settings under **Settings → Text** sometimes not being saved when you change one again right away, such as correcting the send phrase just after pressing Enter. Verenu showed an error and kept the older value.
- On Linux, Verenu needs about 24 MB in the tray, down from about 320 MB. It loads the web engine only when a window opens. About 15 seconds after you close the window, with nothing left to do, Verenu quietly starts over in the tray to give the engine's memory back. Dictation shortcuts pause for about half a second then.
- On Linux, Verenu also gives memory back after you dictate. Once you leave the computer alone for a few minutes, it goes back to those 24 MB by itself. Each linked device takes about 10 MB less while nothing is being synced.
- On Linux, Verenu draws the dictation pill itself instead of keeping a web page open for it. It looks and moves the same, and no web renderer runs any more while Verenu is in the tray. If something about it is wrong for you, **Settings > Developer > Developer Settings > Web pill** brings the old one back.
- On a Mac, Verenu needs about 28 MB in the menu bar, down from about 94 MB, and no web engine runs any more once you close the window. As on Linux, Verenu quietly starts over about 15 seconds after you close the window, or once you leave the computer alone for a few minutes after a dictation. Dictation shortcuts pause for less than half a second then.
- On a Mac, Verenu also draws the dictation pill itself. It looks and moves the same. **Settings > Developer > Developer Settings > Web pill** brings the old one back, and Verenu goes back to it by itself if macOS does not allow the new window.
- The icons on the pill look right on a Mac again. The check mark and the exclamation mark fell apart into short lines there. The circle you see during cleanup and while a model loads is thinner and smoother on every system.
- On Windows, Verenu needs about 22 MB in the tray, down from about 140 MB, because WebView2 no longer runs once you close the window. During and after a dictation it is about 36 MB instead of about 160 MB.
- On Windows, Verenu also draws the dictation pill itself. It looks and moves the same. **Settings > Developer > Developer Settings > Web pill** brings the old one back, and Verenu goes back to it by itself if Windows does not allow the new window.
- Your text appears a little sooner after you stop, because Verenu checks the recording for speech with the model it already loaded for it.
- Closing the main window frees the memory its page used. Before, the page kept running in the background. Opening Verenu again brings you back to the same page. If something you typed is not saved, or a model is still downloading, the page stays until that is done.
- **Settings > Developer > Resources** lists Verenu's own main process, so the rows add up to the total. Windows and macOS now show a size for each process too.
- **Sync now** finishes only once both devices have saved everything the other one had when you pressed it. Before, it could say it was done while the last few dictations were still on their way. If the connection drops first, it says so. Both devices need this version. With an older one, it works as before.
- Device sync is much smaller and faster, above all on a weak signal. A new dictation or edit reaches your other device in a single packet of about 100 to 250 bytes, and while nothing changes, nothing is sent at all. After a dead spot, sync continues where it stopped as soon as the signal is back. After pairing, your Contexts, vocabulary, and newest dictations arrive first and older history follows. Both devices need this version. With an older one, sync works as before. If a firewall only lets Verenu's TCP port through, allow the same UDP port too. Without it, sync still works and uses a little more data.
- The first sync between two devices is about 40% faster, sends about 10% less, and writes about a fifth less to the disk of the device that receives. The newest dictations arrive in about a second instead of ten. Each sync also leaves one line in the log with its duration, records, and bytes, and nothing from your dictations.
- Home, search, and the shortcut that copies your last dictation now go by when you spoke. Before, a dictation that synced late appeared above newer ones.
- Devices on different Verenu versions can sync and pair. Verenu now checks whether the two versions can read each other's data, and only stops when they cannot. It then says which device to update. Both devices need this version or newer first, because older versions still refuse.
- Cloud dictation sends about half as much and waits about half as long on a weak signal. Recordings go to Groq, OpenAI, Google, AssemblyAI, and xAI as FLAC, which holds exactly the same sound as before. Verenu also connects to the service while you are still talking.
- A slow upload is no longer cut off while it is still moving. Before, a 5-second dictation on a very weak signal always failed after 30 seconds. It now takes about 45 seconds and arrives.
- Long dictations are split into paragraphs where you change topic, at every cleanup level. Before, Light told the model not to, so some models returned one block. Short ones stay whole, and you get a list only when you dictate one, also at Strong. Cleanup also drops more filler such as "like" and "you know", and keeps "like" where it means something. If you wrote your own cleanup prompt with the `{{ formatting_rules }}` tag, it gets the new rules too.
- End a dictation with "okay, send it" and Verenu removes those words, pastes the rest, and presses Enter for you. You can change the phrase. Turn it on under **Settings → Text**, or for one context group under **More options**. It is off by default. Verenu presses Enter only after it has seen your text arrive in the same field you started in. If the paste fails, you move to another field, or the app does not show its text, as most terminals do not, nothing is pressed. Not available on Android, and dictation through the API never presses Enter.
- Fixed Linux mouse-button dictation being discarded during a longer hold when the F13 that the mouse sends with Control-Super repeats. An F13 sent with the press is now ignored for the whole hold. Other keys still discard it.
- A dictation from an app that this device does not have shows the app's name and icon. Before, a dictation from your phone could show `Com.Example.App` and a letter on your computer, and the other way around. The device that has the app sends both once, in about 1 KB, after your text. Both devices need this version.
- Times and day headings follow your system's time zone rules. Before, Home showed them an hour off where a government changed its clocks and the web engine on your computer did not know yet, such as in British Columbia since late 2026.
- Insights shows app names instead of IDs such as `com.discordapp.Discord` on desktop. An app that is no longer installed gets a name read from its ID.
- Insights counts one app saved under two IDs, such as a Flatpak and a native install of Discord, as one row. This applies to your existing history too.
- You can start a new dictation while the last one is still being worked on. Before, the last one was cancelled and its recording was added to the new one, a quick tap of the shortcut threw it away, and a press during the paste or a retry was ignored. Now each dictation is transcribed on its own, and the texts arrive in the order you spoke them, each in the window you were in. Nothing is pasted while you are still talking. If several fail, one Retry repeats them all. After a crash, Verenu offers all unfinished recordings as one.
- AssemblyAI now uses AssemblyAI-STT-3.7 in place of Universal 3.5 Pro, which AssemblyAI shuts off around March 1, 2027. The price is the same. If you picked the old model, Verenu moves you to the new one and keeps your other settings. Every language works with it. AssemblyAI does 32 with the new model and the rest with Universal-2. Your vocabulary is now sent to AssemblyAI with the recording, so it can recognize your names and terms.
- AssemblyAI has a faster speech model, **Universal-3.6 Pro (Sync)**. It answers in one request, where AssemblyAI-STT-3.7 makes Verenu upload, wait, and ask until the text is ready. It costs $0.30 an hour instead of $0.21, and vocabulary is included. Verenu uses it for AssemblyAI when you add AssemblyAI from now on. If you already use AssemblyAI-STT-3.7, nothing changes until you pick the new one. Recordings over 20 minutes, languages it does not know, and requests that fail go to AssemblyAI-STT-3.7 by themselves, and then to your backups. It takes your first 100 vocabulary words, those of the current Context first, and cleanup still uses all of them.
- AssemblyAI-STT-3.7 and Universal-2 answer up to about a second sooner, because Verenu asks four times a second whether the text is ready.
- Insights now estimates what AssemblyAI costs.
- A busy disk no longer holds up a dictation. Verenu keeps a copy of each recording for after a crash, and waited for that copy however long it took. Now it waits half a second at most, and not at all when the copy has failed already. The details of a dictation also list **Finish recording**, the time between the end of your recording and the first step, so the steps add up to the total.
- Added Cohere to **More providers**, for speech with Cohere Transcribe 2. You only paste a key.
- Updates and model downloads go on where they stopped when the connection breaks, and wait up to two minutes for it to come back. Before, an update started over from zero and gave up after 30 minutes, even when it was still moving. Cancelling a model download works at once, also while the connection is gone.
- **Check for updates** no longer fails because your network asked GitHub too often. GitHub's API allows 60 requests an hour for everyone on the same internet connection, and Verenu used up to eight for one check. Checks now read the public release feed and checksum file, which do not count toward that limit, and need one request when nothing is new. Opening Verenu again within 6 hours asks nothing. If GitHub still refuses, Verenu says when to try again. Every download is checked against the release's checksum as before.
- Enter your GitHub username on one device and your paired devices use it too. One of them reads the contributions for all, at most once an hour. Disconnecting applies to all of them as well. Both devices need this version.
- Paired devices share the newest version number, so one of them asks GitHub for all. Each device still downloads and verifies its own update, and asks by itself when no other device is there. Both devices need this version.
- Checking for updates costs a few hundred bytes when nothing changed. The model lists in Settings are kept on your device and only sent again when they changed. Before, opening them could take 10 MB, and on a slow connection the model details never arrived.
- Verenu no longer sends an empty `prompt` field to providers you add yourself. It also sends the audio after the other fields, as Cohere's own software does. Requests to Groq and OpenAI are unchanged.
- Usage statistics leave about once a minute in one small compressed request. Before, every event was a request of its own, about ten for each dictation. What is sent has not changed, and turning them off still stops them at once.
- **My own server** (**Use your own address** on a phone) needs one model, for speech or for cleanup. Before, it asked for both unless you changed **Use it for**. If an edit removes a model you use, Verenu moves to another model of that provider, or to your backup when it has none left for that task.
- Updating is one press. Verenu downloads the update, checks it, installs it, and restarts into the new version by itself. On Arch it still asks for your password. This works for the Arch package, the AppImage, and the Windows setup program, and on a Mac when the new app is signed by the same developer. Other installs still open a download. The first update to this version still runs in the old version, so you have to reopen Verenu yourself that one time.
- An update never cuts off a dictation. It waits until your words are pasted. It also waits while something you typed in Verenu is not saved, and offers **Restart without saving**.
- After an update, Verenu comes back the way you left it: in the tray, on the same workspace, and at the same place, without taking focus from the app you are using.
- When a new version has to change how your data is stored, Verenu first makes a copy and shows a small page with the progress. If the change is quick, the page does not appear. A crash or power cut halfway is picked up on the next start. If the change fails, you can try again, restore the copy, or send a report.
- An older Verenu no longer opens data that a newer version saved. It says so and leaves the data alone.
- After an update, Verenu says once which version you are on and what is new. If an update fails or you cancel the password, it says what happened in plain words and keeps running.
- Nightly releases now include an Android APK for ARM64 phones. Stable releases do not yet.
- Verenu for Android checks for a new nightly about once a day, even when it is closed, and shows a notification. Tapping it opens Verenu, which downloads the update and hands it to Android to install.
- Fixed Verenu for Android refusing an update and telling you to uninstall it when its signing key had been handed over to a new one. It now says that only when the key really does not match.
- Verenu for Android stays on beta updates until a stable Android build exists. The switch then unlocks by itself.
- Setup no longer switches you from on-device speech to Groq when you pick a language that no speech model on your device understands. It stays on that step and says so, and you pick another language or a cloud service.
- Setup asks before it downloads a speech model for another language. Before, changing the language could start one at once.
- Leaving the speech test in setup no longer throws away a recording that another app is making through Verenu, and it no longer leaves the microphone on if you had just pressed the shortcut.
- The list of languages in setup opens on Android phones again. It opened behind the page.
- Fixed the Android dictation pill sometimes staying invisible over a text field. If its entrance animation gets no frames, the pill now appears without it.
- Fixed a crash on Android when the phone had restarted and had not been unlocked yet. Verenu now waits for the unlock before reading its saved state.
- Fixed a way for another program on a Linux desktop to freeze parts of Verenu, such as the tray icon, with one malformed D-Bus message. Opening Verenu again would then hang. Verenu now uses a fixed D-Bus library, and a second launch reaches the running app through a private socket that only your user account can open. macOS uses the same kind of socket. Before, all accounts on a Mac shared one.
- Fixed a missing space on Linux when a browser or Electron app has more than one window, and in browsers such as Ardia that keep background tabs loaded. Verenu could read the empty box of another window or tab instead of the one you were typing in. It also no longer trusts an app that suddenly calls a box empty when Verenu pasted there and you touched nothing since.
- Moonshine Tiny, Small, and Medium no longer lose a dictation when the model hears speech but returns nothing, even after the retry added earlier. If no other speech model has text either and the recording clearly contains speech, Verenu makes the model write its best guess. The guess can be wrong. Recordings without clear speech, and guesses that only repeat a word, still paste nothing.
- Verenu can now recover some dictations that Moonshine Tiny, Small, or Medium returned empty even after the retry added earlier. If no speech model has any text and the recording clearly contains speech, Verenu makes the Moonshine model write its best guess. The guess is often wrong. Recordings without clear speech, and guesses that mostly repeat a word or phrase, still paste nothing.
- OpenAI transcription now uses `gpt-transcribe`. OpenAI shuts off `gpt-4o-transcribe`, `gpt-4o-mini-transcribe`, and `whisper-1` on February 26, 2027, so saved choices of those models move over on their own. **Compare two speech models** turns off if that leaves you with only one speech model. Your vocabulary words are now sent to OpenAI with the audio so it can recognize them. Other providers and custom endpoints are unchanged.
- Fixed Insights leaving today's vocabulary and snippet matches out of **Vocabulary used most** when the local date and the UTC date differ. West of UTC, matches made in the evening showed up only after midnight.
- Redesigned the whole app around one look: warmer colors, Inter, a clear type scale, and the same headers, cards, rows, buttons, dialogs, and icons on every page. The light, dark, accent, custom, and Omarchy themes all follow it.
- Pages now switch at once. Before, the old page stayed on screen and animated beside the new one, which froze Linux for about a tenth of a second around Insights.
- Home has the "Hold Ctrl Super to dictate" banner again. Its keys stay down and it says so while you dictate. A new dictation makes room for itself at the top of the list, a deleted one closes its gap, and your total goes up by what you said.
- Searching Home or picking an app no longer swaps the list in one jump. The dictations that do not match fold away while the results move up to the top, and clearing the filter opens the list again.
- Settings search results no longer slide through each other while you type, and narrowing the window during a search no longer leaves the sidebar empty.
- The figures at the top of Home are buttons. Each one opens the part of Insights it comes from.
- Charts, highlights, and progress on desktop now use your accent color, also when it is black or white. Before, they turned blue unless you had picked another color.
- Home shows your total all-time words with today's count, one next step when something is missing, and a history that is quicker to scan, search, filter by app, and copy from.
- Rebuilt Insights. It opens with three figures, words, time saved, and pace, and one chart. Below them are your habits, apps and sites, your words, and speed and cost, and each one opens a page with more. A second menu beside the period shows one context group. New: personal records, the next word milestone, a year calendar, busiest hour and day, filler words removed, corrections you keep making with a button to add them to vocabulary, how long you wait per model, and cost per 1,000 words. Everything comes from history already on the device.
- Every menu, expander, tab, switch, and page change on desktop now moves the same way. Menus unroll from their button, the highlight slides to what you pick, sections unfold, and a new page arrives from the direction you went. A menu opens toward the side with room instead of running out of the window. Reduced motion keeps only short fades.
- Copying a dictation now shows it. A highlight sweeps over the text and the Verenu bars turn into a check. Before, a small green "Copied" appeared.
- **Style** moved from the sidebar into Settings on desktop. Android keeps its own Style page.
- Nightly versions on a computer show a moonlit lake behind the logo instead of the BETA tag. It takes your accent color, moves for a few seconds when you open Verenu, and stays still with reduced motion. **Nightly art** in Settings > Appearance turns it off. It is not available with a custom accent, a theme, or Omarchy colors.
- On macOS, the separate bar across the top of the window is gone. The traffic lights sit in the sidebar above the logo, and in a nightly version the night sky runs up behind them. Drag the top of the window to move it, or double-click there to zoom. In full screen the space for the traffic lights goes too.
- The line above **Settings** in the sidebar is gone. A long list of context groups now fades out there.
- The sidebar no longer shows memory use, which Settings > Developer > Resources already has. Emoji icons line up with the other groups, and pinned groups no longer sit apart from the rest.
- **Turn off theme** in Settings > Appearance goes back to the look you had before the theme, however many changes you made since. A **No theme** tile does the same.
- In Settings > Appearance, modes and themes are now pictures of the same app, with the dictation pill. **Show all themes** unfolds, and the Undo message slides in from the bottom edge of the window. System, Light, and Dark are only here now, not also in General.
- Settings > Microphone & sound lists real microphones by name instead of every audio device Linux reports, such as `surround51` or `sysdefault:CARD=...`. **Show everything** brings them back, and a saved device that is now hidden keeps working and stays in the list. **Test** shows whether Verenu hears you, without recording.
- Pairing with T3 Code no longer sits on "Connecting to T3 Code..." with an empty link box. Your link stays visible, you can cancel, and Verenu connects before it loads your skills. If T3 Code does not answer, Verenu says what to check.
- On Linux, Settings > Models & providers opens sooner. Verenu asked the graphics driver what it supports up to six times on every visit, and showed nothing until it had all the answers. It now asks once.
- Settings > Developer no longer reports "ResizeObserver loop completed with undelivered notifications" as a problem. Showing long dictations on Home caused it, and that is fixed too.
- In Insights, a detail page slides in from the right and the overview from the left. Bars stand flat on their line, grow in, and change shape when you pick another figure. The label under your pointer glides from bar to bar instead of jumping.
- A context group page is now short: where it is used, its cleanup, tone, and instructions, and its words. Rarer choices sit under **More options**. A choice that follows Everywhere says so, such as "Medium (default)". Click a word to edit it, and press Enter to save. Removing an app offers **Undo** at the bottom of the window. New groups can start from an app or a template.
- Settings > Appearance shows modes and themes as small pictures in their own colors, applies a choice at once, and can undo up to 20 changes. The theme editor says in plain words when something is hard to read and can fix it.
- Settings > Sync says whether sync works, which devices are connected, and what to do when something is wrong. **Sync now** syncs every device that can be reached, and a short message explains what syncs the first time you open the page. **What syncs** shows it again. Pairing is a couple of short steps.
- Settings opens in the main window with its own sidebar and a search that reads whole sentences. Each row is a name and its control, and rarely used ones sit under **More options**. Models and Providers are one page.
- Settings > Models & providers on desktop now picks the models for you. Add your keys, and Verenu chooses a speech and a cleanup model from all your providers and uses the others as backups, from the cheapest to the most expensive. **Priority** says whether price or accuracy matters more. Each provider's row shows what it does now and what is wrong with it. Models you chose before stay as they are until you press **Back to automatic**.
- To add a provider, paste its key. Verenu recognizes keys from Groq, OpenAI, Gemini, OpenRouter, and xAI and connects them at once. If a key does not say where it is from, Verenu asks before it sends it anywhere. The same dialog leads to the pages where you get a key, to a longer list of providers, and to your own server. A key the provider rejects no longer leaves a half-connected provider behind.
- Open a provider to add any model it offers, for example one of the hundreds on OpenRouter. **Advanced options** has the exact speech and cleanup models, grouped by provider, with a **Backup** button on each.
- On desktop, models that run on this computer are an optional download that takes over when you are offline or your providers fail. You can also pick one as your main model.
- **Use microphone mute button for dictation** moved from Settings > General to Settings > Microphone & sound > More options, and is now called **Dictate with the mic's mute button**.
- Settings search marks the words that matched, says which page each result is on, and works with the arrow keys and Enter. The setting you open stays lit for a moment. Search in Home marks its matches too.
- Going from Settings back to the app no longer shows both pages on top of each other.
- Settings > Developer opens with what is failing and how often, and shows every recent dictation step by step: recording, transcription, cleanup, and insertion. **Copy report** copies all of it with keys, file paths, and quoted text removed.
- Settings > Integrations lists each tool with its state and one button, and shows what it gives you: the T3 Code skills you can say, or your GitHub activity. The approval window says who is asking and what it may do.
- Rebuilt the Android app's phone layout. It has four tabs in a floating bar, Home, Insights, Groups, and Settings, with search, filters, and the main action above them in reach of your thumb. Each tab keeps its place, popups are sheets you can pull down, and the back swipe closes the popup, then the page, then returns to Home. Buttons are larger, touch feedback follows your phone's setting, and a sheet moves its last row out from under the dictation pill. The old Style page is part of Groups.
- Sync on a phone is one line that says whether it works, your devices, and **Add a device**. Tap a device to sync it, change its address, see what is wrong, or remove it.
- Focus outlines, legal links, and small labels stay readable with pale, dark, and custom accents, and there is a "Skip to content" link for the keyboard.
- Menus, dialogs, and the terms in setup now stay fully on screen in small windows and on phones.
- On Linux, when the desktop's shortcut service starts without Hyprland, Verenu says so once and can restart it for you with **Restart service**. Before, Settings > General repeated a technical error under every shortcut.
- Fixed the Linux close button, which let the page show through it while scrolling. Verenu now draws its own window buttons.
- On Linux, the sidebar no longer redraws the window several times a second while nothing happens. Checking saved provider keys no longer takes a quarter of a second, and opening Insights no longer blocks other database work.
- The dictation pill is one shape that changes as you dictate, instead of two pills that swap. The voice bars turn into the busy mark, then the check. It is smaller, opens and closes faster, and keeps its frame rate when the computer is busy.
- Choose where the pill sits under Settings > Appearance > Pill position: bottom, top, left, or right. On the sides it stands upright and opens toward the middle of the screen. A new position moves the pill at once, even while you dictate. Linux desktops that place windows themselves, such as GNOME and KDE on Wayland, do not let apps choose, and Verenu says so there.
- The pill shows when an on-device speech or cleanup model is loading, with a ring that closes when the model is ready. Longer loads say which model it is. Before, only speech models showed this, and the message stayed up through the first transcription.
- Point at the pill to see what is happening, such as "Sent to Groq, waiting for text", then "Cleaning up with Gemini", then "Pasting into" the app you are in, with the time each step took. The arrow shows more: waits, retries, and backups. In hands-free it also shows the context and cleanup level in use. It works on all four screen edges and never takes the keyboard from the app you type in.
- The pill's bars now follow your voice at any volume. A whisper clearly moves them, a loud voice no longer sits at the top, and a fan or an empty room keeps them still. They are in your accent color, also when it is black or white.
- Errors and warnings no longer turn the pill into a box. They are a small sign and a few words, such as "Didn't hear anything", with **Retry** and **Dismiss** where the pill's buttons always are. Point at the pill for the explanation.
- When the microphone is muted, cannot hear you, or you are too quiet, the pill shows it as an icon in place of the check. You can still finish or cancel. The full text appears when you point at the pill.
- The pill has no shadow. A thin line sets it apart on light and dark backgrounds.
- The pill now takes clicks only on the pill itself. The empty space around it no longer blocks the window underneath.
- On Hyprland, the desktop no longer plays its own window animation on top of the pill's, and the pill ignores window opacity settings. Switching windows just as the pill appears no longer sends the keyboard back to the old window.
- With reduced motion on, the pill changes size only while it is faded out.
- Android: the dictation pill has a new, slimmer look in plain black and white, and uses icons instead of text, so it stays a small pill.
- Android: drag or throw the pill to any edge of the screen and it stays there, or let it sit right above or below the text field at the side of the screen. It no longer covers what you type or floats in the middle, so **Above keyboard, center** and **Middle of screen** are gone. All choices are under Settings > General > Pill position, which now includes the keyboard's mic button.
- Android: the pill moves more smoothly. It keeps the speed of your finger when you let go, and it comes and goes together with the keyboard instead of staying behind for a moment.
- Android: hold the pill still to talk and let go to finish. Move your thumb instead and you drag it, also when it covers the keyboard's mic button. Drag it to the bottom of the screen to hide it for 15 minutes. Home has a button to bring it back sooner.
- Android: errors are a notification that leaves after 6 seconds, with **Try again**. The "Cancelled" message is gone. The recording notification shows the Verenu bars instead of a microphone.
- **Retry** on a failed dictation now says why it failed again. Before, the Android pill always blamed the connection, also for a silent recording or a retry that took longer than 4 seconds, and the desktop pill closed before you could read the reason. The pill also no longer retries an older dictation when the latest one had no sound.
- Other apps can now use Verenu's dictation after you allow them. An app can record and get its own text back, and nothing else: no history, settings, keys, or clipboard. The recording pill names the app the whole time, and you can stop, cancel, or remove its access whenever you want. Websites cannot use it. There is a small JavaScript client, an example, and an HTTP API for other languages. See [Use Verenu dictation in your app](DICTATION_API.md).
- Settings > Integrations now lists the apps and agents that can use Verenu, with what each one may do and when it last used it. You can remove one at a time. Apps that run inside Chrome, Chromium, Brave, Edge, or Vivaldi can ask too, once you add their ID under Browser apps. Flatpak and Snap browsers are not supported.
- Agents and apps now have to show that they can read Verenu's private session file before Verenu asks you about them, so a browser extension or another account on the computer cannot open that request. If you saved the Verenu skill in an agent, update it before you connect that agent again. Access you already gave keeps working.
- On Android, other apps can ask Verenu to dictate and get the text back. You approve each app once, a sheet names the app while it records, and you can remove access under Settings > Integrations. Verenu also answers the standard Android speech request. See [Dictation for other apps](ANDROID.md#dictation-for-other-apps).
- Rebuilt automatic spacing and capitalization. Verenu now looks at the text on both sides of the cursor, at a replaced selection, and at the kind of app, and it knows names, brands, abbreviations, numbers, addresses, lists, quotes, and the punctuation habits of 18 languages. In apps that hide their text, such as terminals, it goes by what it inserted last in that window, so several dictations in a row join correctly. It leaves passwords, commands, and code identifiers as they are.
- On Linux, pasting into the window you dictated in starts up to 60 ms sooner, and Verenu reads text in browsers and Electron apps that it could not read before.
- Fixed the Arch package not starting. The `verenu` command and the app launcher entry stopped with an error about `apprun-hooks`, a system without `alsa-lib` had no audio library for Verenu, and the window could stay blank because the package shipped older Wayland libraries than Arch's graphics drivers need.
- Added a cleanup prompt benchmark for developers. Label archived dictations as good or bad, write what they should have said, and compare prompts and models on meaning, invented words, formatting, latency, and cost. A third of cases are held back from tuning. See [Cleanup prompt benchmark](PROMPT_BENCHMARK.md).
- Verenu now checks provider status and messages every 30 to 35 minutes instead of every 5, and skips the check while idle in the tray. A provider failure still triggers a check at once. Debug builds, tests, and CI no longer contact `api.verenu.com`.
- Added a dictation archive under Settings > Developer, off by default. It keeps a full local record of every dictation, including the exact cleanup prompt and messages, and ignores History retention until you delete it. Audio is a separate switch. You can import existing history, see disk use, export, and delete. See [Data and privacy](DATA_AND_PRIVACY.md#dictation-archive).
- When an on-device model hears no speech and a backup model is not downloaded, Verenu now says that nothing was transcribed instead of asking you to download a model.
- Update checks and the model prices in Insights now download compressed data, about 86% less for an update check and 90% less for prices.
- Restored downloads for Parakeet, Canary, Cohere, and Moonshine Tiny, Small, and Medium speech models, which the local presets on desktop and Android need.
- Fixed Moonshine Tiny losing dictations. A pause before the first word could make it return no text, and some recording lengths made it fail. Verenu now retries from where speech starts. Moonshine Small and Medium use the same handling.
- A microphone that disconnects, or a dictation that reaches the 15 minute limit, no longer discards the recording. Verenu stops and uses what it recorded. A microphone that sends no audio now shows a message.
- A cleanup reply that hits its output limit no longer replaces your dictation with a shortened copy. With an Anthropic-style provider or an on-device model, Verenu now tries your next cleanup model, then pastes the full original text.
- Fixed Linux dictation switching USB headsets and audio interfaces to an input-only profile, which stopped their playback. Echo cancellation that cannot start no longer blocks recording. Volume recovery for an unplugged output now retries less often.
- The terms now apply only to product analytics and Verenu's own service checks. Dictation and cleanup with your own API keys, model downloads, app updates, sync, and integrations work whether you accept, skip, or have new terms to review.
- Verenu can now ask you to review new terms or a new privacy policy without an app update. It checks the current versions at launch. If the check fails, or returns an older or invalid version, nothing changes. If the server refuses an acceptance as outdated, Verenu shows the current versions to accept. Turning off Verenu service checks also turns off the launch check.
- Skipping the terms prompt no longer shows "No internet connection".
- Text is pasted slightly sooner after a dictation in which a dictionary term was corrected, or when unused vocabulary cleanup is on. Verenu now updates those usage counts after the paste instead of before it. Other dictations are unchanged.
- Long dictations with dual transcription and cleanup set to Off now merge in one cleanup call. Verenu cut the reply short after about 100 words, or a few sentences of Chinese or Japanese, then paid for and discarded the same short reply from each backup model.
- Setup is new, and built so that your own words are on screen within a couple of minutes. It recommends a cloud model with your own API key, and Groq gives you one for free. If you would rather have no account and no key, a free speech model (99 MB, or 31 MB on Android) is one button. You can practice the shortcut while it downloads. A more accurate one then downloads in the background and takes over by itself.
- The bars in setup move with your voice while you dictate, so you can see that Verenu hears you.
- Menus open toward the side with more room and stay inside their page. Type the first letters of a choice, such as a language, to jump to it.
- After your first words, setup asks for the first choices on one screen: writing style, tone, language, headphones or speakers, theme, shortcut, and models. An example sentence is rewritten as you change them, and everything already has a sensible answer picked.
- The dictation you make in setup now shows as Verenu in History instead of "Unknown app".
- Setup never tests dictation that cannot work. It uses the model, provider, and language you picked, says when the keys were let go too soon, when only one of them is down, when nothing reached the microphone, or when you are offline, and throws practice recordings away.
- Leaving setup early lists exactly what is still missing, with a button for each. Setup continues where you left it, and does not repeat a test you already passed.
- On macOS and Android, setup asks for the microphone right before the first recording, and for permission to type only after your first words appear.
- Added **Send feedback** in Settings > About and **Report** beside a failed dictation. Both open a short form in the browser. The link includes only the app version and operating system.
- Insights counts words about twice as fast, which shortens loading for long histories. The figures are unchanged.

- Refreshed cloud cleanup recommendations with GPT-6 Luna, Gemini Helium, Grok 4.3, and low-cost OpenRouter options. Insights now uses OpenRouter rates only for OpenRouter calls. Transcription choices are unchanged.
- Tapping the dictation shortcut instead of holding it now tells you what to do: hold while you speak, or double-tap for hands-free. Setup says to keep the keys down while you talk. After setup, a small notice appears at most three times, never once you have finished three dictations, and never for a double-tap.

- Product analytics now turns on when you accept the terms, as setup and Settings > Privacy already said. A choice to turn it off is kept, and nothing is sent before you accept. Turning it off deletes the local analytics ID and any unsent events.
- On Android, analytics no longer uses a separate PostHog SDK, which contacted PostHog before you accepted, kept its own ID, and could send queued events after you opted out. Android now uses the same code and rules as desktop, and old SDK data is removed on update.
- Verenu starts slightly faster, most noticeably on slow disks. Opening the database now saves its schema refresh once instead of about 40 separate times on each launch.
- Fixed cleanup deleting words you dictated. "I'll let you know." no longer becomes "I'll let.", and a list such as "step 1, step 2" up to "step 6" no longer collapses to "step". "You know" is still removed as a filler when a comma sets it off.
- Analytics now records why a dictation failed and which provider failed, separates failed cleanup from a clean result, counts short, quiet, and silent recordings as discarded instead of failed, and reports skipped setup steps and settings correctly. Events are kept on disk while offline and sent in order. See the [analytics contract](ANALYTICS.md) for the full list.
- Analytics now says where setup stops and why, how local model downloads end, and whether the first dictation after setup worked. A dictation that fails because the chosen speech model is not downloaded has its own category. These events use fixed categories and are sent only while analytics is on.
- "Delete my data" and the setup page now describe the analytics ID correctly, and say that events already sent are not deleted.
- Updated serde_json and spake2 (now on curve25519-dalek 5.1) to address four security advisories, and replaced yanked serde, pin-project-lite, clipboard-win, and yoke-derive releases. Pairing with T3 is unchanged: the new spake2 produces the same shared key as the old one in both directions.
- On Linux, the app process keeps about 25 MB less memory after a run of dictations, because freed audio and network buffers can now be returned to the system.
- On Android, a drag that lands while Verenu briefly cannot find the keyboard's mic key no longer moves a pill that is set to cover it. Before this, the pill could be saved at a screen position and stop covering the mic until you changed the setting back.
- The first on-device cleanup after the cleanup model loads finishes sooner on desktop. The model now reads its fixed instructions while you are still speaking instead of after you stop.
- Importing a backup with analytics turned off now stops analytics right away instead of after a restart.
- On Android, "Cover the keyboard's mic button" works again when the pill position is set to a screen position. The pill now covers the mic whenever the keyboard has one, and the saved position is only used for keyboards without a mic key, as the setting describes. Phones that already saved a screen position by accident cover the mic again after updating, with no setting to change.
- On Android, the pill no longer stays hidden as "offline" after Android briefly blocked Verenu's background network access. The offline check now follows the network Android reports instead of a lookup that returns nothing while the block is on.
- On Linux, Verenu's web process no longer keeps growing as you dictate. It now drops rebuildable caches when it gets large, which saved about 40 to 60 MB after 100 to 150 dictations in testing.
- Fixed Linux dictation on Hyprland 0.57 starting a second recording as you let go of the shortcut, which then ran until you pressed the shortcut again. Holding one key and double-tapping the other now enters hands-free instead of toggling it on and off and discarding the clip as too short, and a tap stops hands-free recording even within three seconds of starting it.
- The Linux dictation pill no longer gets a title bar from Omarchy's titlebar plugin.
- Brought the T3 Code integration up to date with current T3 Code releases. It now needs T3 Code 0.1.16 or newer. Pairing accepts `t3code://` app links and Tailscale addresses. One skill with an unusual name or a very long description no longer stops every skill from importing, and skills turned off in T3 are left out. Dictating into the stable T3 Code app on Windows is recognized. Terms that differ only in how an accent is stored no longer block dictionary sharing. Pairings with older versions keep their saved skills and ask you to update T3 Code.
- Agents with diagnostics access can now find out what is wrong with dictation. `diagnostics.snapshot` starts with a list of problems and the next step for each, and the new `diagnostics.dictations` shows how each recent dictation went: result, failure category, timings, models, and applied settings.
- Diagnostics answers for agents can no longer contain dictated text. Log messages are rebuilt from Verenu's own message templates with only numbers and known names filled in. Verbose logs no longer include transcript previews, and error messages no longer quote a provider's answer.
- On Windows, AltGr+C types its character again instead of copying your last dictation. Copy last dictation stays on Ctrl + left Alt + C.

- Appearance has its own Settings page. It opens with a live preview of the current look, then lays out mode, accent color, themes, and font as picture cards instead of plain rows. Accent colors sit on the page as swatches with a custom hex field, themes show a preview of each palette and filter by dark or light, and nine built-in themes were added: Dracula, Rosé Pine, Rosé Pine Dawn, Everforest, Kanagawa, One Dark, Gruvbox Light, GitHub Light, and Paper. A new interface font setting switches the app between Inter Tight, the platform's system font, and JetBrains Mono. When a theme is active, the page says which one and how to return to the standard colors, and Reset puts mode, accent, and font back to their defaults. General keeps a System, Light, and Dark switch with a link to the full page.
- Models and Providers are now one page, **Models & providers**. It opens with one sentence that says where your voice goes and what that costs, or with what is broken and a button that fixes it. A short list compares this computer, Groq, Gemini, OpenAI, and the rest by price and by where your voice goes. Connecting a service shows three steps for getting a key, explains what a key is, and checks it before saving. You can switch to on-device models with their download size and memory shown first, undo a switch, add a backup, and turn on offline use with one switch each. Exact models, backup order, the cleanup prompt, "Compare two speech models", and memory settings are under **More options**. Saved keys, models, and fallbacks are kept.
- Settings was reorganized. Pages are grouped into Dictation, Your data, and App, and every description is one short sentence with longer details behind an info button. Audio is now **Microphone & sound**, and the shortcuts, input device, and language you need most are on General. Muting, lowering, and pausing music are one choice instead of three settings. A failed dictation is explained on General until it is fixed, with the key field right there. A dot in the sidebar marks the page that needs attention.
- Settings search understands plain questions such as "stop it muting my music", finds settings by their old names, and says what a setting used to be called.
- Insights was redesigned as a set of cards. Four headline tiles show words dictated with the change from the previous period, time saved compared with typing at 40 words per minute, speaking pace against typing, and active days with your current streak. New cards show your rhythm by hour and by weekday, how your words split across context groups (select one to filter the page), and what cleanup changed, including words before and after cleanup and terms learned. The daily chart marks your average day, and the cost card shows the cost per 1,000 words. When older dictation text has expired from history, the cleanup card says its comparison covers only saved dictations. Cards and charts animate in, numbers count up, and changing the range or context updates the figures in place. Small samples no longer produce sweeping labels, and very large figures and long model or context names fit on phone widths.

- Insights, Style, and context group pages now share the Home layout. These pages use the same centered column as Home, so the title stays in one place as you move between them. Settings and the legacy Dictionary and Snippets pages keep their own widths and start their titles on the same line. A context group shows its words, dictations, and last use in the header like Home, lists its apps and sites in one strip with the add actions inside it, and shows vocabulary and snippets as plain rows. Style cards carry a radio mark for the selected level and line up their example sentences. Menus on context pages and in the sidebar match the other dropdowns, and the term and snippet dialogs match the context group dialog.
- Fixed the Insights cost table, where usage figures overlapped the cost column, and a missing space in the longest-streak line. Errors on the Style and context group pages use the standard callout. A view that is still loading no longer prints "Loading…" into the page, and setup no longer draws a focus box around each step's heading.
- Agents can request long-term local access on Linux and macOS. The approval dialog identifies long-term requests and lets you choose permissions; temporary access remains the default. Revoke access in Privacy or disconnect the agent.
- The agent approval dialog has an "Allow all" button that grants every permission in one step. An agent that has saved the Verenu skill on Linux or macOS now offers long-term access and reuses it in later sessions, so you approve it once instead of every time.
- Added an optional unused vocabulary cleanup interval of 7 to 60 days. Activity syncs across supported paired devices, and deleted entries can be restored with their Context assignments and corrections. Snippets are unaffected.
- Fixed on-device Gemma cleanup downloads, which failed their integrity check after every full download. Every on-device cleanup model now downloads from a fixed version, and Gemma no longer downloads an unused image file of about 990 MB. Installed models are unaffected.
- Dictionary terms can set the confidence needed for replacement. High gives the cleanup model more discretion and skips automatic replacement when cleanup is off or unavailable. The setting applies across contexts that share the term.
- Settings pages were tightened and made consistent. Group headings are smaller, descriptions use the full row width, and General fits in two screens instead of three: appearance modes sit side by side, themes list two per row, and Startup and Compatibility merged into one App group. Audio has two groups instead of four, with the fade controls inside the volume row. In Models, "Advanced models" moved into Model settings. About lists Setup with Updates.
- Settings warnings share one look. Shortcut conflicts, the microphone gain tip, volume save failures, the "settings changed outside this screen" notice, and an unavailable sync listener now use the standard callout. Shortcuts you cannot change here appear as keycaps instead of buttons.
- Fixed the auto-learn status line showing "Latest: ()" when there was no activity, and a blank device name on the Sync page.
- Fixed several visual glitches in the main window. Returning to Home shows your history at once instead of a loading message and a setup notice that pushed the page around, opening Settings no longer nudges the whole window, the sidebar lists hold their position while they swap, the history search field opens and closes smoothly, the Models and Providers settings appear in their saved state, and refreshing Insights no longer moves the charts. Switches move at the same speed as other controls.
- On Windows, starting the on-device cleanup engine no longer opens a console window, which could take focus from the app you were dictating into and stop the paste.
- Home gives more room to your dictation history. The word count, speed, and streak moved into the page header and stay visible on narrower windows, the history sits in one reading column, and the shortcut card shrinks to a one-line reminder once you have dictated. Each history row now shows its actions button faintly before you hover.
- Pinned contexts in the sidebar take one line each, with their app and website icons beside the name. The pin marker and context age were removed; the "More contexts" label is easier to read.
- Light and Medium cleanup of long dictations, and of much shorter Chinese or Japanese ones, no longer cuts the reply off. Verenu used to pay for and discard the same short reply from each backup model, then paste the text without cleanup. Dictations over about 235 English words or 430 Chinese characters now get one 6 second attempt per model instead of two 3 second ones.
- Updated bundled SQLite to address a security advisory and made dependency audits block nightly releases.
- The first launch after updating from 0.21.0 or older no longer takes minutes with a large history. Verenu read the whole history again for each dictation, so 5,000 dictations took well over 10 seconds on an older laptop and larger histories far longer, with no window shown. Later launches also stop reading the whole history to check word counts.
- Session logs now redact secrets in webview error messages before shortening them, and treat an unterminated API key or authorization value as a secret to the end of the line.
- Verenu shares the dictionary from the Context assigned to the T3 app, including Everywhere, with the paired T3 environment. It updates terms and their mistranscription values in the background and retains ownership across reconnects and interrupted updates. T3's shared dictionary has a 100-entry limit, and simultaneous edits in T3 can race with a sync. Pairings without settings access need to be reconnected once. T3's pairing API does not expose per-device cleanup instructions or snippet expansion, so those cannot be synced through the pairing.
- Fixed a Linux Hyprland loop where an unrelated config error made Verenu rebind and reload Hyprland every few seconds. Only config errors from Verenu's own bindings count as failures, and automatic rebinds now back off and stop after five attempts.
- On Hyprland, Verenu in the tray no longer starts `hyprctl` every few seconds to check your shortcuts. It listens for config reloads instead, so the cancel key works again right after a reload, and reads the bindings over Hyprland's socket. On every desktop, Verenu no longer checks for agent access requests every second while its window is hidden.
- Arch package upgrades repair inaccessible runtime directories left by older releases.
- Long dictations now start transcribing sooner after you release the shortcut. The speech check stops as soon as it has found enough speech instead of scanning the whole recording. Which recordings count as speech is unchanged.
- Linux updates and developer reinstalls report when installation finishes and prompt users to quit and reopen Verenu.
- Isolated development sessions no longer send desktop cleanup-failure notifications; the in-app notice remains available.
- Added a Terms of Service and Privacy Policy prompt at first launch and when the version changes. The Terms version is 2026-11-03 and the Privacy version is 2026-11-03.1. Skipping keeps analytics and Verenu's own service checks off. Settings > Privacy shows the install ID, consent status, Accept terms, and Delete my data with a pending state.
- Reduced sync traffic with negotiated compression and smaller history payloads, and reduced database index storage for new installations.
- On Linux, keep the microphone mute-button monitor running until dictation starts receiving audio, avoiding an interruption while switching capture streams.
- NVIDIA RE-USE setup now reports recognized download, disk, permission, and integrity failures instead of suggesting every possible cause.

- Migrate saved Gemini 2.5 Flash selections to Gemini 3.5 Flash Lite ahead of retirement.

- Settings polish. NVIDIA RE-USE setup now shows a percentage and the current step inside its card while it downloads. Settings pages fade out before the next one fades in. Settings cards use a surface closer to the page color. Integrations are now cards. Audio values (microphone gain, volume, fade times) roll their digits instead of jumping. "Advanced volume fades" and "What you can say" share one animated disclosure, and the voice command help is shorter and sits inside its card.
- The Linux dictation volume setting now targets the selected system volume instead of a percentage of the current volume. It never increases audio that is already quieter than the target.
- Fixed restored Linux clipboard items becoming unavailable after Omarchy's clipboard watcher stops reading them.
- Settings rows now sit in rounded cards, one card per group under each heading. In General, each shortcut's help text and Linux shortcut status moved inside its row, so Shortcuts is one card instead of rows split by loose paragraphs.
- Fixed nightly snapshots to update the Rust lockfile and compare changes against published nightlies, so failed attempts do not suppress later releases.
- The local model loading pill now uses the same shimmering label as Transcribing, Cleaning, and Pasting instead of a spinner.
- Local primary speech and cleanup models begin loading in the background after three seconds of continuous dictation.
- On Linux, verify that playback was unmuted after dictation, retry transient restore failures, and retain failed restores for another attempt.
- Restore paused media when a shortcut cancels a just-started dictation, including when another recording starts immediately afterward.
- Added experimental NVIDIA RE-USE noise reduction in Audio settings for Linux x86_64 with a compatible NVIDIA GPU. The optional local runtime downloads separately and verifies the GPU before use.
- Redesigned Settings > Models. Pick a Cloud or Local AI setup (Balanced is marked Recommended) and Verenu sets the speech model, clean-up model, and backups. A new Active models card always shows what is in use, with fixed label and action columns and fixed row heights so text no longer shifts when values change. Advanced Models adds Change, backup editing, prompt editing, and the single/dual strategy. Memory policy and Models folder now live under Local models.
- Dropdowns now share one radius scale, hover, open, and focus treatment across the app. The trigger, menu, and rounded options use matching concentric radii, selected options stay highlighted on hover, option focus rings are no longer clipped by the menu, and native selects match custom ones. The two Models dropdowns now use the shared `CompactSelect`.
- Redesigned Settings into grouped vertical sections. The sidebar now groups pages under Dictation, AI, Data, System, and Verenu. A new **Text** page holds Cleanup, Smart spacing and capitalization, Automatic caps lock detection, Voice commands, and Auto-learn corrections, which moved out of General and Privacy. General is now Shortcuts, Speech input, Appearance, Startup, and Compatibility; Appearance and Themes use vertical lists instead of card grids. Audio is grouped as Microphone, While you dictate, Hands-free, and Sounds. Privacy merges the cleanup cache status and Clear Cache into the cache row, and merges Export and Import into one Backup row. Auto-learn activity is now a status line under Auto-learn corrections. About merges Version into Updates and drops the duplicate License row (the footer and Source row still state MIT). Settings search follows every move.
- Dictation pill bars use consistent widths and rounded ends, while their heights respond smoothly to audio.
- Nearby devices can use their detected Tailscale addresses when pairing and syncing, even when their advertised LAN addresses are unreachable.
- Paired devices remember discovered LAN and Tailscale routes and retry them when another route is unavailable.
- On Linux with glibc, Verenu releases unused database cache while the main window is hidden and dictation is idle. The cache is rebuilt as needed when history is read again.
- The Linux offline indicator no longer runs a continuous pulse animation, reducing idle CPU use while offline.
- Paired devices can share cleanup cache results through sync, reducing repeated cleanup requests when the same configuration is used. The cache privacy setting remains local.
- Fixed the Dictionary editor moving focus back to the term field while entering a common mistranscription.
- Redesigned the Providers page. One list shows only the providers you have added, with icons for transcription and cleanup instead of descriptions. The plus button opens a single flyout that adds built-in, preset, local, or custom providers, and adding a built-in or preset provider now needs only an API key. Added missing logos for more presets and fixed the flyout's close button overlapping the window controls.
- Redesigned the Sync page. Paired and nearby devices share one Devices list with icon actions, the Tailscale setup is two steps, synchronous muting no longer has its own heading, and the pairing and remove dialogs use shorter text.
- Agents can manage vocabulary and snippets, preview and undo bulk deletions, and patch Context settings with a stale-read check. Agent access can be limited by capability, with a local change audit and local mechanical usage counts.
- Insights now shows vocabulary replacements and snippet expansions for the selected date range and context. Detailed counts start with this update and are marked incomplete for older saved dictations.
- Redesigned Settings > Integrations to match the rest of Settings: flat rows, a themed animated actions menu, and no About panels. In the shared T3 skills dialog, checkboxes replace the copy buttons so you can leave individual skills out of what is sent to cleanup. The dialog keeps a fixed size while you search and fades at the list edges.
- Removed Basic from cleanup choices in Style, setup, and Contexts. Choose a cleanup level and model independently. Existing Basic settings continue to run locally until changed.
- New browser dictations include the detected website hostname in history when available, and history search matches websites. Earlier entries remain unchanged.
- Added optional Linux PipeWire echo cancellation and a dictation audio volume control: 0% mutes, 100% leaves playback unchanged, and intermediate levels fade smoothly. Fade timing is available under advanced controls. Partial volume reduction requires PipeWire's PulseAudio service and `pactl`; echo cancellation uses the default microphone and PipeWire's echo-cancel module.
- Linux keeps the selected dictation shortcut when it conflicts with a desktop binding and reports the conflict instead of silently switching to another shortcut.
- Linux ARM64 pull request checks build a Debian package and make it available as a CI artifact.
- Unified provider warnings (missing API key, rejected key, quota or outage, local model not downloaded, unavailable models, and similar) into one shared callout with error, warning, and info styles, clear copy, and a button that opens the fix. Home, setup, Settings > Providers, Settings > Models, the model picker, and error toasts now use the same component.
- Fixed automatic Caps Lock detection on Hyprland so dictation follows the active keyboard's lock state.
- Adjusted microphone gain automatically during detected speech to help keep the voice level consistent as its volume changes. The microphone gain setting sets the target level; the default is recommended for most microphones.
- Verenu registers a small discovery guide for detected agent harnesses so an agent asked to manage Contexts or settings can find the packaged control skill. Saving the full control skill and enabling agent access remain separate user choices.
- On Linux and macOS, agents can request access in the running app. An approved grant can be shared by local agents until Verenu quits. The setup guide recommends Contexts from retained usage and existing assignments, with optional browser-history inspection only after explaining its privacy implications.
- Smoothed the dictation pill's error animation. The native window now finishes growing before the error pill animates into the new space, so a message or card is never painted into a window that is still catching up (the flicker when the pill resized to fit an error, most visible on Linux/Hyprland). With reduced motion enabled, pill states now cross-fade without sliding, scaling, or width morphs.
- Expanded privacy backups to include retained transcription history and Insights. Imports deduplicate retained records, preserve unrelated activity, report uncertain aggregate overlaps, and match app targets conservatively across devices. Backup files contain private transcription text; credentials and device-local state remain excluded.

- Fixed the flicker when switching pages, Settings sections, Style tabs, and context groups. The leaving panel faded out too fast, so both panels were half-transparent at once and the background showed through (coverage dipped to 74%). It now stays opaque while the new panel rises (98% minimum). Scroll now resets without moving the page that is still on screen, and the transition no longer rewrites accessibility attributes on every frame.
- Updated About, update checks and installer validation, package metadata, and documentation to use the `Verenu/Verenu` organization repository.
- Sync now starts by default and is available in Settings without the experimental developer switch. Existing disabled flag values no longer prevent startup or synchronous muting.
- If nearby discovery cannot start, sync continues using saved connections while Verenu retries discovery.
- Nearby discovery now updates the advertised address when a device changes networks, so paired devices can reconnect without restarting Verenu.

- Made dictation pill bars use a consistent pixel width and spacing at fractional display scales, including on Hyprland.
- Reduced dependency info and repeated parser-warning noise, included subsystem names in session logs, and added a filtered current-process log query with retention and suppression counts for agent debugging.
- Text inputs no longer show colored accent outlines, rings, or glows when focused; focused fields only get a subtle neutral border change.
- Redesigned Settings > Developer around debugging. Overview now ranks findings with numbers (failing stages, a dominant pipeline stage, retries, cache misses, memory growth, idle CPU, heavy child processes, chatty or slow operations, log spam), shows where dictation time goes, and **Copy report** puts a compact plain-text report on the clipboard for pasting to an agent. Failures group by cause with per-failure copy and jumps to the trace and its logs. Pipeline shows stage timing (avg, p95, max) and an expandable waterfall per run. Logs add a Problems filter, repeat collapsing, and one-click copy. Runtime, Activity, and Storage merged into Resources, and Fault Injection moved into Developer Settings. The page no longer counts its own polling as app activity.
- Added in-app approval for local agents, with matching codes, one-hour grants and a Privacy control to revoke access without restarting Verenu.
- Expanded opt-in agent control to vocabulary, snippets, sub-apps, more validated settings, shortcuts, sync and credential management, while keeping credential reads and arbitrary database access unavailable.
- Added an atomic agent Context settings patch that preserves omitted fields and supports explicit clearing, reducing accidental loss of Context instructions and formatting overrides.
- Disabled Hyprland blur and shadows around the Linux dictation pill so transparent space stays clear on newer Omarchy desktops.
- Added Linux support for Pause media while dictating in Settings > Audio. Verenu pauses playing MPRIS media players and resumes only those players after dictation, leaving already-paused, stopped, and closed players alone. Mute PC Audio remains a separate option.
- Moved the GitHub chart explanation from the Insights info popover to About GitHub in Settings > Integrations.
- Reduced desktop analytics ingestion by reporting feature adoption and healthy input states once per app session, and deduplicating repeated sanitized errors while preserving severity and recovery changes. Dictation counts, outcomes, stage timings, and failures keep their existing frequency. Documented the separate PostHog billing limits needed to prevent paid ingestion.
- Release installer workflows now validate the required PostHog project ingestion token and HTTPS host before building. Release compilation fails closed if analytics configuration is lost; local analytics-off builds and the in-app opt-out remain supported.
- Updated ZIP extraction and TLS certificate dependencies to resolve six dependency-audit advisories blocking release analytics CI.
- Improved dictation capitalization and spacing around closing quotes, Markdown-wrapped sentence endings, ellipses, Unicode sentence punctuation, and indented new lines. Leading dictated punctuation now participates in the sentence decision, URL and mention casing stays intact, and unreliable caret text cannot suppress spacing on the reliable side. Added a reusable insertion edge-case corpus and optimized-build benchmark.
- Direct Anthropic cleanup and model discovery now use API version `2026-10-21`. Third-party Anthropic-compatible endpoints keep `2023-06-01`, and an explicit `anthropic-version` extra header selects either version. New-version cleanup rejects removed sampling overrides (`temperature`, `top_p`, `top_k`) with instructions to remove them or select the older version.
- Linux tray icons now identify Verenu by name and open its window on left-click. Right-click keeps Open Verenu, Settings, Relaunch, and Quit, and appearance changes still update the icon.
- Added T3 Code pairing in Settings > Integrations. Import skill names and descriptions from all providers and workspaces into one shared list, with duplicate names shown once and no workspace selection required. Refresh daily or manually. Explicit spoken skill requests become canonical `$skill-name` mentions only while dictating into the T3 desktop app. Contexts enable this by default with a per-Context opt-out. Requires T3 Code 0.46 or newer, a compatible pairing protocol, and cleanup enabled.
- Reworked the T3 Code and GitHub cards in Settings > Integrations. Each service has a compact card with a three-dot actions menu on the right. Healthy connections no longer show a status label, and the card states only what needs attention. The T3 skill count opens a searchable list of exact `$skill-name` tokens with per-row copy. Version, refresh timing, offline behavior, and privacy details moved behind each card's info control. Disconnect asks for confirmation first, and Reconnect keeps the current T3 connection until a new pairing link succeeds.
- T3 pairing accepts direct localhost and private LAN HTTP links without Tailscale. Failed pulls and expired pairing credentials preserve the last imported skills until a successful pull or disconnect. Enlarged the T3 Code and GitHub integration logos.
- T3 cleanup receives the full imported skill-name list and lets the configured model resolve clear invocation requests, including fuzzy and shortened names. Ordinary speech and skill references that are quoted, discussed, or negated stay as spoken. The server accepts any listed identifier selected by the model and rejects only newly invented skill names. Descriptions and skill bodies stay local. Default logs expose catalog capture and handoff as booleans for troubleshooting. Cleanup-provider failures preserve the transcript without converting skill references.
- Cleanup rejects truncated chat responses and explains when reasoning exhausted the output budget instead of reporting a missing `content` field. T3 skill validation logs acceptance and whether cleanup changed the transcript, without recording its contents.
- Live pipeline tests can capture delivery independently of provider fixtures so synthetic speech exercises the configured providers and imported catalog.
- Model pickers open with a small batch per provider instead of rendering every discovered model at once. Search covers the full catalog, current selections stay first, and more models remain available in each provider group while catalogs refresh or a provider is offline.
- Redesigned the model picker as a single minimal list. Search sits at the top, provider tabs show only providers with a saved key plus on-device models, and your main model and fallbacks are pinned first as 1, 2, 3. Click a model to make it main; hover to add or remove a fallback. Model IDs stay in the tooltip and search, and a custom model ID is offered when a search finds nothing. Download progress, the on-device runtime, and unverified models stay available. Transitions are smoother and respect reduced motion.

- Linux Cancel dictation and Switch to hands-free shortcuts can now be changed in General settings, including when unavailable. Each selected key stays on this device, is checked against desktop shortcuts, and recovers when its conflict is removed.

- Fixed Mute PC Audio letting playing audio leak into the start of a dictation. The output is now muted, and the mute confirmed, before the microphone opens, instead of after it and after the start cue. On Linux a confirmed mute takes about 20 ms (the mute used to begin roughly 660 ms after the hotkey when start sounds were on). The wait is capped at 250 ms, so an unresponsive audio server cannot delay dictation, and the log records the mute-to-record time. The start sound is skipped when the mute is confirmed, because it would play into the muted output.

- Reworked the microphone gain advice in Settings > Audio. The "enable noise reduction" tip no longer appears when noise reduction is already on; at high gain it now points at the usual cause, a system input volume that is set too low. Each recording logs its input level and the share of samples clipped by the gain, with a warning when the gain is clipping the signal. Troubleshooting covers checking PipeWire and hardware capture levels.

- Added default-off English voice commands for punctuation, line breaks, mentions, and rollback within the current dictation. They require selected English and cleanup other than Off; Auto and other languages skip the rules. Saved snippets, clipboard payloads, quoted text, and code are protected from deterministic edits.

- Fixed nightly release preparation failing on CRLF version files. The release snapshot check accepts those line endings while continuing to reject trailing spaces.

- macOS bundles and unbundled development builds include the Swift concurrency back-deployment runtime required by Apple Intelligence cleanup, preserving the macOS 11 minimum.

- Apple Intelligence cleanup uses the official Apple icon and can be selected explicitly during onboarding on supported Macs, independently of speech recognition. If it becomes unavailable during setup, completion pauses until it is ready or the choice is turned off.

- Added opt-in Apple Intelligence dictation cleanup on eligible Macs running macOS 26 or newer. It runs on device without an API key, reports system availability, and uses only configured recovery models when cleanup fails. Existing model selections remain unchanged.
- Added local Apple Speech on macOS with required on-device recognition, and CPU whisper.cpp Small and Large v3 Turbo on desktop. Whisper model downloads verify pinned SHA256 hashes. Apple Speech uses macOS permissions and language assets without a Verenu model download.
- Added separate macOS 14 Apple Silicon FluidAudio Parakeet Ultra, 110M, and Japanese engines with explicit, revision-pinned model downloads, plus an optional English CTC vocabulary booster. Speech adapters use a bounded immutable vocabulary snapshot from the captured Context. Portable Whisper does not use WhisperKit or the Apple Neural Engine.
- Fixed the dictation pill's missing app icon and aligned Linux window identity with the installed desktop entry so panels can resolve Verenu's icon.
- Added "Verino" to the built-in Verenu vocabulary corrections, including existing dictionaries.

- Added opt-in synchronous muting in Settings > Sync. Recording temporarily mutes reachable paired devices that also opt in, including saved Tailscale connections. Audio restores after recording, cancellation, disabling the feature, or a lost connection. Android recovers the saved media level after a service or process restart when it remains at zero. The preference stays local to each device.

- Insights now uses GitHub's profile contribution calendar as its primary activity source, including anonymized private counts only when the profile owner enables them on GitHub. It falls back to clearly labeled public commit search when the calendar cannot be read. Connect a username in Settings > Integrations, with a suggestion from GitHub CLI or Git configuration when available. Counts cover the last 90 days, refresh automatically every 15 minutes, cache locally, and keep unknown days distinct from zero.

- Android: hold the idle pill to dictate and release to stop, in addition to tapping. Dragging the pill still works: start moving right away, or hold the recording pill.

- Added the Android updater scaffold using the existing automatic checks: ABI-specific APK selection, SHA256-verified private downloads, package/signing-key/version-code checks, and Android installer approval from the app. APK names follow `Verenu_<version>_android_<abi>.apk`. Android offers no update until compatible release assets exist; nightly APK publishing remains deferred.

- Android Settings, Contexts, Insights, dialogs, and setup now use layouts sized for phones and foldable screens.
- Strengthened CI and agent verification with strict skipped-test handling, complete owned-session test discovery, native capability/platform evidence, Android Kotlin/JVM checks, native WebView PR checks, workflow linting, and exact-source nightly release verification. Headless sessions now validate supported hotkey chords without probing host shortcuts, while production still checks OS availability. Startup fingerprint mismatches report changed repository paths and file digests without source contents. Added Context lifecycle, populated-cache clearing, accessibility, and visual regression coverage.
- Queued runtime icon updates on the UI thread, including tray-handle lookup and disposal, to prevent unsafe reference-count access during concurrent appearance saves. Added an owned-session concurrency regression.
- Fixed Linux mouse-button dictation cancelling immediately when the mouse sends F13 alongside Control-Super. F13 is accepted only with the initial press; later shortcut keys still discard the hold.
- Linux Cancel dictation and Switch to hands-free no longer fall back to function keys. Unavailable controls disable stale bindings, including after a portal disconnect; changed keys replace their previous bindings.

- Android pill placement is now reliable and draggable. Hold the pill and drag it, and it snaps to the nearest position and saves it to Settings, which updates live. A new "Pill position without a keyboard" setting decides where the pill rests when a dictation outlives the keyboard; it now defaults to the bottom of the screen instead of the top, and offers a full grid of positions (left, middle, right, top, bottom). The pill still covers the keyboard's mic button by default, including before the first sync with the app. It remembers its last placement across restarts and picks up changes made in Settings as soon as the keyboard opens instead of up to two seconds later.

- Fixed Android onboarding starting over after Verenu is closed and reopened, for example after signing in to a provider in the browser to get a key or visiting system settings for permissions. Setup now resumes on the step you left, with the provider you chose, and no longer restarts if the backend is slow to answer on a cold start.

- Android now starts with a higher microphone gain (4.5x instead of 3.5x), because phone microphones record quieter than desktop ones. A gain you already chose is kept.

- Reduced settings-loading IPC calls, sped up pill placement on Hyprland, and shrank the production app bundle by excluding browser mocks.

- Restored desktop dictation telemetry for recording completion, pipeline stages, delivery, and final outcomes. Each run keeps its own correlation ID across asynchronous processing. Failed insertion no longer counts as delivery, and cleanup recovery is recorded as fallback success. The existing telemetry preference and content restrictions still apply.

- Fixed installed Linux windows tiling or stretching when a release executable is renamed. Verenu uses a stable GTK app ID and installs its main-window and dictation-pill policies automatically on Omarchy Quattro, including first launch. Volume, playback, and brightness keys no longer cancel held dictation.

- Fixed Linux global shortcuts failing when Verenu is launched outside an editor or terminal with a known app identity. Verenu now registers its own portal connection, reconnects after listener failure, and shows persistent shortcut errors with the cause and recovery guidance in Home and Settings.

- Fixed the Android Microphone gain and Sound effects volume sliders rendering as thick slabs. They now draw a slim rounded track with a centered, touch-sized thumb.

- Linux Context matching now keeps the captured app and window title throughout dictation. Executable aliases also match sub-app rules, including T3 Code's differing Wayland class. Website detection activates Chromium's accessibility tree, distinguishes windows sharing a process, recognizes more browser app IDs and channels, and ignores ambiguous or changed targets. Localhost websites are detected too. Address-bar reads have a hard deadline and never stack workers.

- Fixed Linux system notifications failing with a nested-runtime panic. Update, model-ready, and service notices now send with Verenu branding and report delivery errors so failed update and service notices can retry.

- Enabled Linux update checks and installation for the official Arch package and portable x86_64 AppImages. Downloads require SHA256 verification and a database backup. Pacman updates use polkit authorization and retain signature and dependency checks; AppImage replacement keeps the previous image. Update controls show progress, errors, and when a restart is needed. Nightly releases now build and hash Linux installers, including Arch-compatible prerelease package versions.

- Added desktop-only Paste in Chunks in Context Advanced settings. It inserts small pieces with pauses for CLI prompts, preserves the clipboard, and stops remaining chunks when focus or clipboard ownership changes.

- Fixed Linux shortcut capture rejecting Ctrl + Super when the WebView reports Super as an OS key.
- Added copyable Tailscale connection details, remote code-based pairing, and a saved connection editor in Sync. Setup explains relayed multi-device sync and Android foreground limits. Android enables nearby Wi-Fi multicast discovery while Verenu is visible.
- Redesigned the Sync page. Paired devices keep their status, last sync, and route in one row, and the Connection editor opens inside that row. Tailscale setup is a three-step flow with a copy button that confirms, and a newly paired device offers a reminder to give the other side a way back. Pairing shows connecting, code, and checking phases, and its dialogs no longer sit under the phone sidebar. All motion follows the shared reduced-motion settings.
- Multi-device hubs promptly relay imported settings and counter-only updates. Busy peers end the connection attempt without probing alternate LAN addresses, allowing simultaneous edits to recover promptly.

- Paired devices automatically sync committed edits from either side within the next 750 ms check, with queued follow-up sessions and retry backoff. Existing pairs can save a persistent Tailscale route. Connection errors include the destination port and firewall guidance. Provider/model choices remain local; the open General settings page refreshes shared values after sync.

- Home history, lifetime totals, app filters, and Insights now refresh after a device sync completes, including sessions that only merge lifetime counters.

- Split cloud priorities from Local AI choices in grouped model lists. Each row opens model and fallback details, with one row expanded at a time and the standard Settings dropdown style. Cloud presets can prepare on-device recovery for speech and cleanup. Quality keeps dual transcription to catch hallucinated additions and reports when only one transcript succeeds. Cleanup failures preserve completed speech. Automatic priorities can use private session timings while Advanced selections keep their explicit order; local speed tests use bundled synthetic speech. Recommendations respect language support and confirmed catalog retirement.

- Unified remaining Settings dropdown controls with the compact Insights style and kept privacy retention and model strategy menus within narrow panels.

- Removed field-specific microphone buttons from term, vocabulary, and snippet dialogs. Normal hotkey dictation can now paste into Verenu's captured main window on Windows instead of falling back to manual paste.

- Reduced the Linux dictation pill window to fit its capsule and context chip, with room for animation. It grows for longer errors and shrinks afterward. Passive recording and processing states stay click-through, while visible controls accept clicks inside the capsule. Delayed state updates can no longer make hold-to-dictate interactive.
- Removed app context hints from settings, onboarding, sync, and cleanup requests. App and website matching still selects Contexts locally.
- Tightened shared cleanup prompts and transcription instructions. Cleanup preserves uncertainty and meaningful qualifiers, and Strong restructures without summarizing. Stable rules precede request-specific vocabulary to improve prompt-cache reuse.
- Hardened cleanup caching with exact, versioned request hashes and validation against current transcripts. Results now expire after two idle days or seven days total. Privacy settings show cached text size and local session reuse counts, and can disable persistence while clearing stored results. Old normalized cache keys are discarded on upgrade.

- Linux app icons now use the desktop's icon theme resolver, including inherited themes, category icons, and Flatpak exports. Missing or failed icon requests can retry when the picker reopens.

- Android keeps the dictation pill available offline when all selected active models run on-device. Settings > General adds "Hide pill when offline", enabled by default for network models and their fallbacks; turn it off for LAN-hosted models.

- Android: every phone now defaults to the Qwen 2.5 0.5B cleanup model with Moonshine Tiny speech. The 1.5B preset is gone (cleanup was too slow on real phones); 1.5B and larger stay available under Advanced Models, and 0.5B carries the Recommended badge. The model picker no longer freezes the app on a phone: it is now a full-screen page above the bottom bar, opening on the current provider's models, with no row animations, blur, or keyboard pop-up. The provider list is a row of chips, rows are touch-sized with Download, Delete, and add-as-fallback buttons always visible, and the 0.5B model is listed first on phones.
- Android: dictation targets now work. Contexts attached to apps match the app you start dictating in, and Contexts attached to websites match the page open in Chrome, Firefox, Brave, Edge, Samsung Internet, Opera, DuckDuckGo, Vivaldi, or Kiwi (only the host is read, never the URL or page text). The app picker lists the apps installed on the phone with their real icons and name-ranked search. Sub-apps are hidden on Android.
- Android: the pill states were redrawn to match the desktop pill. Recording, cancelled, and error are 34 dp capsules with borderless glyph buttons (a muted X on the left, retry or undo on the right) and a plain centred label; the error pill is the flat dark-red capsule with a ring, no icon, no title. Over the keyboard (the default) every state sits inside the keyboard's top row on the mic key and grows to the left, vertically centred on that row. Over the keyboard each state is as tall as the mic key, so the keyboard's own chips behind it stay covered. The busy states (Transcribing, Cleaning up, Pasting) drop the spinner for the desktop's dimmed label with a bright band sweeping across the letters.
- Android: the pill now appears about as soon as the keyboard does (about 270 ms to about 130 ms after the field gains focus in testing). It treats a sliding keyboard as already docked, remembers where each keyboard keeps its mic key, and re-checks immediately instead of a tenth of a second later. Settings gains slide and rise transitions between the list and each section, a growing indicator on the bottom bar, and press feedback. Fixed Save and Clear buttons from the Providers page showing over the Settings list.
- Android: context groups can be edited and deleted from the Contexts screen (an Edit button under the name; delete is inside the editor). The group editor is a full screen. The Add app and Add website pickers dock above the keyboard instead of jumping across the row. Opening Settings no longer pops up the keyboard. Verenu is portrait-only.
- Android: forms and sheets now sit above the keyboard instead of under it. The page resizes when the keyboard opens, the bottom bar steps aside, sheets keep their actions in view, and the focused field scrolls into view. Settings has its own search box. The cover-the-keyboard-mic-button pill placement is now the default, so the pill no longer floats over the text being typed.
- Linux echo cancellation now works with any microphone you pick, not only the default one, and covers the first words of a dictation. Verenu does the cancelling itself, so your speech is no longer muted along with the echo, dictation starts sooner than before with echo cancellation on, and no virtual microphone is added to PipeWire. If it cannot run, Verenu says why in a notice and in Settings > Audio, and still records the dictation.
- Android: the recording notification now uses a minimum-importance, silent channel with no lock-screen content. Android requires a notification while the microphone service runs, so it cannot be removed entirely, and some versions still show its small icon.
- Crash reports now name the Verenu source file and line where the app failed, for both the app and its interface. They never hold a path from your device, the error message, or anything you typed or said. They are only sent when analytics is on.
- Reworked the Android layout. Settings is now a list of sections that opens each one on its own screen with a back button (a list beside the section on unfolded windows), replacing the scrolling tab strip that cut off sections. The bottom bar has a tonal active indicator and keeps its tabs together on wide windows. Switches, buttons, inputs, and sliders are larger touch targets, type is larger, and wide windows use a centred reading column. All of it is scoped to Android; desktop is unchanged.
- Android pill: the cancelled notice now has an X that dismisses it and a back arrow that restarts the dictation, instead of any tap restarting it. A cancelled notice no longer lingers at the top of the screen when the keyboard closes. Error notices show what failed, the specific reason, and a labelled Retry button (or just dismiss when retrying cannot help). The X is drawn as one stroke, which fixes the brighter centre it had when translucent. The pill also appears sooner after the keyboard opens.
- Added an opt-in authenticated local agent API and Node CLI for native settings,
  Context groups, prompt diagnostics and bounded history reads. Added an optional
  metadata-only failure journal with explicit retention, a Linux audio-route
  policy example, and a skill installer with per-harness permanent-install consent.
- Made Everywhere a saved global configuration inherited by every dictation. Targeted contexts can override tone, cleanup, and smart formatting; add instructions, vocabulary, and snippets; and use group-specific correction patterns. App/site/sub-app targets still select one context, with more specific targets taking priority.
- Sync now requires protocol v3 on both devices to preserve explicit smart-formatting overrides. Update both devices before syncing.
- Added custom providers in Settings > Providers. Connect an OpenAI, Anthropic, or xAI compatible base URL, name the transcription and cleanup models it offers, and optionally configure an API key header, non-secret headers, and cleanup request options. Models appear under the provider's name in Settings > Models. Keys stay in the native credential store; local endpoints can work without a key. Removing a provider removes its selected models and repairs the fallback chain. Adding a provider starts from a searchable preset picker with about 30 unofficial presets for cloud APIs, Anthropic-style endpoints, and local servers such as Ollama and LM Studio. Presets only prefill the form; Verenu does not test or support those vendors, and every field stays editable.
- Reworked Appearance with visual color-scheme cards, a theme gallery, and saved custom themes. The corner theme editor previews changes across the app, stays open during navigation, and restores the previous appearance when cancelled.
- Added instruction editors to the cleanup and Personal Tone tiles. Edits change only the instructions injected by each preset, with reset to built-in defaults and an audit against the composed system prompt before saving.
- Fixed Save and Clear labels overlapping on the API Keys page when the inactive action was disabled.
- Added automatic cloud model discovery with capability metadata, daily and manual refresh, an updateable AssemblyAI catalog, and cached model lists for offline use.
- Added Android local speech recognition and cleanup with APK-bundled ONNX
  Runtime and llama.cpp. Android 9+ can download models and dictate offline;
  phone presets favor Moonshine Tiny and small Qwen cleanup models, with
  transcription-only presets on low-memory devices.

- Split frontend IPC routing from browser mocks and their model/Insights fixtures,
  preserving existing imports and loading mocks only in preview mode. Corrected
  contributor setup and verification instructions, consolidated stale agent
  planning notes, and ignored local environment and test-report artifacts.

- Added source-bound agent verification, owned real-backend browser sessions,
  synthetic speech checks, native WebView tests, and independent agent test
  evaluations. Test reporting now distinguishes unavailable live checks from
  passes, fails executed optional checks, and retains retry failures. Test
  servers use owned ports instead of reusing or stopping another session.

- Fixed history rows and app filters displaying Linux window IDs instead of installed app names, including existing history entries and Wayland IDs that correspond to a short desktop window class.

- Hotkey capture now records the full held combination and saves on release, with no fixed two-key limit. Windows tracks arbitrary key chords; macOS and Linux support multiple modifiers with one trigger key. Detected conflicts and unsupported combinations report an error and keep the previous binding. Home and setup display the entire saved combination.
- Added native macOS correction reads for Auto-learn and tied learning and rejection to the original editable control on Windows, macOS, and Linux. Monitoring now anchors the text actually inserted, retries slow accessibility reads, accepts single-word dictation, and requires a stable edit before recording evidence. Learned brand capitalization and split names apply to later dictations, short technical corrections can accumulate real evidence, and pending observations last 30 days. The regression matrix now checks real detector confidence and promotion instead of supplying invented scores.
- Fixed local cleanup model downloads omitting the shared engine. Local AI presets wait for the engine as well as model weights, and the picker offers engine installation for existing downloads. The dictation pill now replays its context label after startup.

- Added automatic redacted log files per app session, with 30-day retention, a 256 MiB folder budget, background batched writes, and automatic pause/resume when disk space is low. Documented log locations for agent diagnosis.
- Added custom icons for Context groups: emoji, and one- or two-character badges with a softened background and chosen text color. Icon colors use a permanent row of preset swatches plus a native custom-color button. Emoji render without a background, including saved ones. The right-click color popup in the Context editor is gone.

- Reworked parts of onboarding. The analytics arrow is now a centred icon. The models step is titled "Speed or accuracy?" and no longer offers Local AI to people who picked a cloud provider. English leads the language list. The Try It result eases in with a short glow instead of snapping. The API key walkthrough ends on a fifth "paste your key" slide, replacing "I've got my key", and the existing Skip for now still applies. The final summary is compact, shows each choice (models, writing, language, audio), and its step numbers are centred.

- Added OpenRouter and xAI as bring-your-own providers in Settings > Providers and the model picker. OpenRouter transcribes through its JSON `audio/transcriptions` endpoint and cleans up through chat completions; xAI transcribes with Grok Voice Transcribe (`/v1/stt`) and cleans up through chat completions. Providers now declare a separate cleanup and transcription adapter, so one provider can mix wire formats. Cleanup skips always-reasoning models on both. Neither provider appears in the one-click presets or the setup wizard, and their model lists are not live-synced, so any model id can be entered in Advanced Models.
- Detect Android text-field length limits before insertion, preserving the existing field and copying the full dictation instead of partially inserting it. The pill now explains when the dictation is too long for the field (including Samsung's 100-character app search).

- Fixed Android app-search dictations falling back to manual paste after privacy-indicator or notification events changed the remembered app to System UI. The focused editable field now determines insertion eligibility, and system/keyboard windows no longer replace the app target.

- Stopped Android paste attempts from stacking accessibility timeouts when an editor stops responding. Insertion now reuses one focused field, bounds focus discovery and readback retries, and preserves the text on the clipboard when it cannot confirm the edit. It does not issue a second paste after an uncertain result.

- Reworked the Android dictation pill after on-device testing:
  - New **Pill position** setting (Settings → General): above the keyboard at center, left or right, top of the screen, middle of the screen, or under the camera hole. It changes live.
  - The pill no longer spawns mid-keyboard and jumps: it waits for the keyboard's bounds, fades in at its final spot, and eases between positions. It no longer blinks off and on when focus or system windows change (hiding is debounced).
  - While a dictation is running with the keyboard closed, the pill stays on screen as a small docked recorder (waveform, timer, stop) and returns to the keyboard when it reopens, instead of vanishing while still recording.
  - The recording row uses the desktop pill's visualizer: 12 mirrored bars driven by the recorder's 10 ms peak envelope and redrawn every display frame, replacing the ~4 Hz level bars. Added a recording dot and timer, a clear Stop button, spinner stages, and animated width/color transitions between states.
  - The pill is near-black in both themes (it vanished against a light keyboard) and follows Verenu's own appearance setting.
  - Fixed pasting that could loop on "Pasting…": the target is now the field focused at that moment rather than a remembered foreground package, retries every 350 ms, and after a few seconds with no field the text is copied and the outbox cleared with a clear message. Empty fields no longer get their hint text ("Search") inserted in front of the dictation.
  - Foldable inner display: the Home page no longer overflows next to the sidebar.
- Made the Android build work end to end, verified on an API 34 emulator with synthetic speech through the real Groq pipeline:
  - Restored the Android manifest snippet, strings resource, and the `VerenuOverlayView`, `VerenuKeystore`, and `VerenuDictationService` sources that the Android port merge dropped, so `scripts/android-sync.mjs` and the Gradle build succeed again. The shared `analytics` module now compiles on Android (still only registered on desktop), and a missing PostHog token no longer crashes debug builds on launch.
  - The accessibility service now starts the Rust backend itself (a background-mode `MainActivity` launch) when Android restarts the app process, re-pushes saved API keys once it is up, and waits for it before the first recording, instead of failing with "Could not start recording" until the app had been opened by hand.
  - Fixed a native abort when the audio stack outlived the Activity (opening Settings after backing out of the app): the audio context is now the Application context rather than a destroyed Activity reference.
  - The pill now appears reliably when the keyboard reopens on an already-focused field and over WebView text fields, sits just above the keyboard instead of covering the app's header, and uses larger text, bigger touch targets, and a high-contrast color pair.
  - Fixed layout bugs: the Home screen no longer overflows the phone width, setup permissions cards have side padding, Save/Clear no longer overlap in API Keys, and the bottom navigation clears the system gesture bar.

- Fixed Linux context groups falling back to Everywhere when an app's window class differs from its saved executable target. Matching now tries the captured process's executable after website and window-class matches.

- Calibrated the sidebar RAM bar to a locally saved average from the first hour of sampled usage. Typical usage fills half the bar on each device instead of topping out at a fixed 400 MB; calibration resumes across restarts and the MB reading stays unchanged.

- Fixed the Linux dictation pill drifting off-centre ("teleporting") and its Cancel/Confirm/Dismiss/Retry buttons ignoring clicks. The pill window no longer resizes with its content, which raced Hyprland and left the window box and the drawn pill out of step; it is now one fixed transparent window with the capsule centred inside it, so every state morph is pure CSS animation. Only the capsule itself accepts clicks, the rest stays click-through, placement is re-checked after mapping, and the window stays mapped long enough for the exit animation to play. Verenu also clears a user `no_focus` rule on the mapped pill, since Hyprland otherwise skips the pointer entirely for such windows.
- Fixed Linux double-tap hands-free activation starting a second recording and showing a short-recording error. The first tap's capture now stays open for conversion. Modifier-prefix rejection uses a separate action so mouse-mapped Ctrl+Super and other shortcuts cannot cancel an active hands-free dictation.

- Fixed Linux Settings showing Windows wording: Start on Boot now says "Launch Verenu when you log in" and Appearance says "Follow your desktop".

- Reworked user-facing errors for recording, provider access and request limits, local models, downloads, backups, sync, permissions, and local data. Messages explain the failure and give a next step, preserve full recovery instructions, and link to the relevant settings where available. Copy, model deletion, and update failures now show feedback instead of only logging an error; a failed update check no longer reports that Verenu is up to date.
- Linux recording failures now explain when no microphone is detected and suggest reconnecting it or selecting another input in General settings.

- Fixed LAN sync skipping edits made during snapshots, partially applying failed batches, losing Context snippet assignments across batches, retaining removed app targets, and lowering lifetime totals from stale relayed counters. Manual sync now waits for the result, receiving peers update their status, and incomplete transfers or settings-save failures report errors. Pairing uses its full approval deadline and confirms only after trust is saved. Added a focused `npm run test:sync` gate with encrypted two-device fixtures and three-device relay coverage on one machine.

- Reduced Linux memory retention by disabling WebKit's browser resource and back/forward page caches in the main window and dictation pill. On glibc builds, freed native allocations are returned to the OS during the existing idle maintenance cycle, including after local models unload.
- Fixed a WebKitGTK crash on Hyprland/Wayland by forcing the shared-memory renderer transport. Disabling DMA-BUF left accelerated compositing without a backing store.
- Fixed the September 21 nightly build failure: bumped `@tauri-apps/plugin-notification` to 2.4.0 to match the Rust crate (Cargo had resolved `tauri-plugin-notification` to 2.4.0 while the npm lockfile still pinned 2.3.3, and the Tauri CLI aborts on any major/minor mismatch). Also added a PR check that fails fast when any Tauri plugin's Rust and npm versions disagree, so this class of drift breaks a PR instead of a release.
- Fixed Linux automatic spacing and capitalization focus lookup: AT-SPI Collection queries now use valid match modes and find editable fields directly instead of focused browser document containers. Accessibility is requested at startup, metadata queries activate Chromium/Electron renderer trees, and rich-text cursor reads follow embedded paragraphs to their actual text and caret. Insertion logs report context availability without user text.
- Fixed Linux dictation reliability for hold-to-talk and hands-free: the portal hotkey thread now reconnects with backoff instead of dying silently (a dead thread stranded recordings with no way to stop them), and releasing then quickly double-tapping the chord carries the just-recorded audio into the new hands-free session instead of stranding it behind a Continue offer.
- Added Escape-to-cancel on Linux: a trigger-less portal cancel action dispatched through a bare-Escape Hyprland bind that is only installed while a chord is held, hands-free is active, or transcription is running — Escape is never swallowed while idle.
- Made the Linux dictation pill clickable in button-bearing states (hands-free Confirm/Cancel and error/retry controls), so a hands-free dictation can be ended with the mouse. Click-through is still used for passive states and the first-reveal guard keeps the pre-realize Wayland abort impossible.
- Ported the microphone mute-button dictation toggle to Linux: a mute→unmute pulse on the selected mic (PipeWire source mute via `pactl subscribe` plus a digital-silence PCM fallback for USB buttons that zero samples without flipping a mute flag) toggles hands-free dictation, matching the Windows behavior.
- Fixed inflated word totals: history, lifetime, and daily counts now use spoken words (snippet triggers and punctuation-only tokens excluded) instead of a raw whitespace split. Existing databases are repaired on open, refunding the overcount from the lifetime total.
- Fixed multiple Verenu sessions running at once on Windows: a newer launch
  now asks the older session to shut down cleanly and takes over after it has
  released its instance lock, including when dev and packaged builds overlap.
- Added a Developer setting to automatically enable Developer mode on startup.
- Removed the microphone calibration step and Audio-page calibration controls; manual microphone gain remains available. Rejected quiet or speech-free captures now make a quick follow-up dictation more sensitive for a bounded number of attempts, including explicit retries.
- Fixed Windows dictation appearing to freeze after CPAL reported that the
  microphone stream was no longer available; the dead recording now shuts down
  promptly and shows a microphone error instead of later reporting a misleading
  "Recording too short" rejection.
- Added sub-apps: a place inside an app (a Discord server, a Slack workspace, a VS Code project) matched by a window-title rule. Press Ctrl+Alt+Shift+S (Cmd+Option+Shift+S on macOS) in the window to capture it; Verenu suggests a rule, shows whether it matches, and saves it with a name to the sub-app list. Add sub-apps to a context group from its page with **Add sub-app**; each belongs to one group at a time. Assigned sub-apps take priority over website and app targets and show on the pill as "Context · Sub-app". **Settings → Sub-apps** lists them, removes them, and changes the capture shortcut. Sub-apps sync as their own list and are included in backups with the same cross-device app matching.
- On Omarchy, the **System** appearance now follows the active Omarchy theme across the whole UI (the separate Omarchy choice is kept only for installs that already saved it): surfaces, text, lines, overlays, shadows, the dictation pill, error/success/warning colors (when the theme's red, green, and yellow are vivid enough to read as status), and the default accent come from the theme's `colors.toml`, light/dark follows the theme, tray icons match, and `omarchy theme set` applies live without a restart. A custom accent still takes precedence.
- Fixed Linux dictation misfires on Omarchy: Ctrl+Super is also the start of many Omarchy shortcuts, so pressing another key while the chord is held now cancels that dictation instead of recording or transcribing it. It no longer arms the double-tap hands-free gesture, and a chord pressed within 400 ms of such a shortcut is ignored. Space (hands-free) and Escape (cancel) still work during a hold. Omarchy themes now keep text and lines neutral instead of tinting them with the theme color.
- Added a **Custom** appearance mode on Windows, macOS, and Linux: enter background, text, and optional sidebar and surface colors as hex codes (or start from a Catppuccin, Tokyo Night, Nord, Gruvbox, or Solarized preset) and the whole UI, dictation pill, native title bar, and tray icon follow live. The palette is validated, stored as `custom_theme`, and included in backups; like the other appearance settings it stays device-local.
- Made backups portable across devices: restoring a backup rebinds each Context's app targets to the closest app installed on the new device (for example `chrome.exe` to `google-chrome`), leaves out apps with no local match so the Context still imports and can be edited later, and reports linked, matched, and left-out apps in the import summary. Linux app icons now load from desktop entries and the icon theme.
- Brought Linux closer to Windows feature parity: Mute PC Audio now mutes the default PipeWire/PulseAudio output while dictating and restores only a sink Verenu muted; smart capitalization/spacing and AutoLearn read the focused text field through AT-SPI (Chromium and Electron apps need `--force-renderer-accessibility`); website contexts read the browser address bar through AT-SPI; dictation payloads are kept out of clipboard history and the clipboard is cleared afterwards when nothing textual was there before; Context targets are tagged per platform so synced Windows/macOS targets no longer show or match on Linux, and the target app is resolved even after focus moves.
- Added a developer-only **Ruin accessibility** toggle that dumps a compact diagnostics block into the OS accessibility tree for agent SnapShots: git SHA/branch/dirty, pipeline events, providers, mic, and stable `data-debug-id`s. Off by default. It does not include API keys, clipboard phrase, cleanup prompt text, logs, or dictated history.
- Added an optional Windows Audio setting to toggle hands-free dictation with a mute→unmute pulse on the selected microphone. Matches the selected mic across WASAPI/CPAL name variants, watches the endpoint mute bit plus USB/headset hardware mute controls on the capture path, and uses a digital-silence PCM fallback when those controls are absent — releasing that idle capture client before dictation opens the mic so the pill visualizer is not starved. Mute watching runs only while the setting is on.
- Removed orange from the native and packaged app icons. Runtime icons now use a pure black-and-white pair that follows light and dark appearance modes instead of the selected accent color.
- Fixed hands-free conversion from an active hold-to-talk dictation ending when
  the original Windows modifier chord is released; stale release events now
  have a three-second handoff window before hands-free stop gestures are
  accepted.
- Replaced the Insights speaking-pace dial with a tick-scale meter that matches the rest of the page: the tile is now left-aligned on the same baseline grid as its two neighbours, quarter marks make the scale readable at a glance, the scale ceiling grows to always clear your personal best, and the best itself is marked on the scale instead of only being named underneath.
- Fixed the main window stuttering and spiking CPU when dragged or resized quickly on Windows: moving the window no longer re-runs title-bar and icon updates per mouse event, resizes coalesce to a single refresh once the size settles, title-bar metrics are only forwarded when visible values change, and themed icons reuse cached artwork instead of re-rendering on every focus or settings event.
- Restored the Windows tray icon's classic proportions — the accent-theming rework had grown the waveform to fill ~70% of the tile edge to edge; it sits back inside the tile with real margins, keeping the sharper native-size rendering.
- Recolored the running tray, taskbar/window, and macOS Dock icons with the selected accent while preserving their existing light/dark backgrounds and bundled launcher icons.
- Added an automatic light-mode contrast backdrop for transparent app icons whose artwork is mostly white, keeping them visible without changing ordinary colorful or dark icons.
- Switched the default accent from terracotta to theme-neutral black in light mode and white in dark mode. Custom accents still override the full accent scale; the Home hotkey tile keeps colored accents exact and only lifts near-black neutrals to white for contrast.

- Context group app targets now survive versioned/nightly app updates by matching a close replacement name with publisher/developer evidence on Windows and macOS.
- Prevented the same "Often mistranscribed as" variant from mapping to multiple terms in one context group, with prompt filtering for older conflicting data.
- Reworked cleanup prompting around one default shared by every model, with explicit rule priority, conservative ambiguity handling, multilingual preservation, self-corrections and repair commands, spoken symbols and spelling, technical-token reconstruction, restrained formatting, safer number treatment, and context-assisted disambiguation.
- The first sync with a new device is several times faster, and it no longer holds up dictation for seconds at a time. Verenu now checks activity totals once per batch instead of after every received record, and reuses its database statements. Paired devices that have nothing new to exchange also do about a tenth of the work every 30 seconds.
- **The cleanup prompt is now a single template used by every model**, edited from Clean-up → Edit prompt. It used to be stored per model, so an edit made on your default was silently ignored the moment a fallback model took over. An existing per-model edit is carried over.
- Fixed Gemini 3 requests failing with `Thinking level MINIMAL is not supported for this model` — affected both cleanup and transcription on newer Gemini 3 flash models, which accept `low` but not `minimal`.
- Fixed the cleanup prompt editor opening in the bottom-right corner instead of centred.
- The model picker now lists every model a provider reports, not just the curated ones, behind a **Show N more models** toggle at the foot of the list — so a newly released model is selectable the day it ships without waiting for a Verenu update. Non-text models (image, TTS, embedding, and similar) are filtered out.
- Fixed the model picker's search icon sitting below the centre of the search field.
- Fixed the settings sidebar highlight blinking off the item under the cursor while the selection pill travelled to it.
- Added a **Legacy pages** toggle (Settings → General) that hides the standalone App Mappings, Dictionary, and Snippets pages by default in favor of Contexts, and brings them back — along with a heads-up that they're no longer actively maintained — when turned on.
- Contexts is now hidden from the primary nav while Legacy pages is on, so there's only one place to manage app tones, vocabulary, and snippets at a time.
- Fixed the App Mappings list playing an entrance animation for every existing row on first load; rows now only animate on actual reorder, matching the Dictionary list.
- Reduced the context group name limit from 120 to 30 characters and added a live character counter, and enforced it client-side with an input `maxlength` (previously unenforced, allowing names that overflowed the page).
- Fixed the context icon color picker rendering as a full-width bar instead of a compact popup near the click point.
- Context group websites are now checked for DNS existence before being saved, so a typo can't silently create a website target that will never match anything.
- Added a subtle pop-in animation when adding an app or website to a context group, without replaying it for the rest of the list when switching between context groups.
- Added `docs/CONTEXTS.md` and marked App Mappings, Dictionary, and Snippets as legacy pages across the docs.
- Fixed the Insights page stacking its summary tiles too early on narrow windows, stranding the gauge in a half-empty row — the hero band, heatmap rail, and vocabulary sections now adapt to the available column width and stay side by side down to the minimum window size.

- Reduced dictation memory allocations by encoding Gemini and OpenRouter audio directly into a preallocated JSON request, releasing cached WAV uploads before cleanup, and trimming completed PCM buffers before retry storage. Native windows now load browser test mocks only in browser preview mode. Added repeatable audio-request allocation measurements.

- Deferred secondary pages, settings sections, onboarding, and optional dialogs until opened. The development worker skips loading the application UI. Settings search and keyboard focus wait for deferred sections, and failed loads offer an app reload.
- Dictation into the search of the Windows Start menu no longer fails when Start opens slowly. Before, if you pressed your shortcut before Start was there, Verenu aimed at the window behind it and said that nothing was focused. It now follows you into Start, types the words there without using your clipboard, and never brings another window to the front, which would close Start. If Start closes first, Verenu offers you the text as after any other failed paste.
- In a search box, Verenu leaves out what makes a dictation a sentence: the period, question mark, exclamation mark and commas, the capital at the start, and line breaks. "What is the weather in Paris?" becomes `what is the weather in Paris`. Names, `node.js`, `3.5`, "AT&T", web addresses, and marks you ask for by name stay, and snippets and vocabulary come out as you wrote them. It works in address bars and in search boxes of apps and websites that say what they are, on Windows, macOS, Linux and Android. Chats and boxes such as "Search or ask AI" still get normal text.

## 0.18.1

- Removed orange from the native and packaged app icons. Runtime icons now use a pure black-and-white pair that follows light and dark appearance modes instead of the selected accent color
- Fixed hands-free conversion ending when the original Windows modifier chord is released, and added a short handoff window for stale release events
- Replaced the Insights speaking-pace dial with a tick-scale meter that keeps the best pace visible and scales to the user's history
- Reduced Windows main-window CPU spikes and stutter during fast dragging or resizing by coalescing refresh work and caching themed icons
- Restored the classic proportions of the Windows tray icon while keeping accent coloring for running tray, taskbar, window, and macOS Dock icons
- Added light-mode contrast backdrops for transparent icons whose artwork is mostly white
- Switched the default accent to black in light mode and white in dark mode while preserving custom accent colors
- Made context app targets survive versioned and nightly app updates when publisher or developer evidence matches
- Reworked cleanup prompting around one shared template with clearer rule priority, multilingual preservation, safer number handling, and context-assisted disambiguation
- Added a model picker option for every text-capable model reported by a provider, while filtering out image, TTS, embedding, and other non-text models
- Added a Legacy pages toggle for the older App Mappings, Dictionary, and Snippets pages, with Contexts now serving as the primary home for location-aware settings
- Added website DNS validation, context name limits, character counts, compact icon color selection, and focused add-item animations
- Improved Insights responsive layout on narrow windows and fixed several settings, prompt-editor, and list-animation issues

The 0.18.1 release description, installer assets, hashes, and platform-specific download details are available on the [GitHub release page](https://github.com/Verenu/Verenu/releases/tag/v0.18.1).

## 0.18.0

The 0.18.0 release notes, installer assets, hashes, and platform-specific download details are available on the [GitHub release page](https://github.com/Verenu/Verenu/releases/tag/v0.18.0).

## 0.15.1 beta - Audio & Polish

- Added configurable dictation sound cues for start, stop, cancel, and error transitions.
- Added a Windows-only option to pause active media sessions (Spotify, YouTube, etc.) during dictation and resume them afterward.
- Added macOS-only exclusive microphone access so other apps can't capture audio while dictating.
- Switched the Windows main window to native OS title bar chrome, recolored to match the app theme.
- Fixed the Windows tray Relaunch action silently closing the app instead of restarting it.
- Hardened the dictation pill window against exposing native chrome in hands-free mode on Windows.
- Evened out the Dictionary and Snippets sort segmented controls' selection highlight.
- Fixed Caps Lock casing getting partially undone by contextual capitalization when dictating mid-sentence.
- Fixed the dictation pill clipping on the first recording shown after switching monitors.
- Tightened the hands-free start chime timing and animated the pill's move across monitors.
- Signed macOS release builds with a persistent self-signed identity so permission grants carry over between updates.
- Replaced the periodic HTTP connectivity probe with native OS connectivity checks, eliminating background network traffic for that check.
- Organized project documentation around `docs/` instead of scattering full policy files at the repository root.
- Added GitHub issue templates for bug reports and feature requests.
- Added public docs for architecture, testing, release process, troubleshooting, security, support, code of conduct, and RAM/reliability constraints.
- Added npm package metadata and macOS signing script aliases so documented commands resolve.
- Refactored oversized backend Rust modules (`commands/settings.rs`, `main.rs`) into focused modules with no behavior change.

Installer hashes:

| File | SHA-256 |
| --- | --- |
| `Verenu_0.15.1_Apple_Silicon.dmg` | `51eb5d40be4814d460efe9baf6c6214652961dd3abbeee2e32b19178899b1529` |
| `Verenu_0.15.1_Intel.dmg` | `6770f15a82809c09741d4ef2b64e4428798bc865f0b7aea2be87a964e8407c2f` |
| `Verenu_0.15.1_x64-setup.exe` | `ac36e31871a4919e08f0d0a17386df65c77b4374f96eab908d15643d83de0f8c` |
| `Verenu_0.15.1_x64_en-US.msi` | `f605697435d7ce75ea1e1f6ecebc0e370d61158e8c97e410a1c8ab4b8fbe7ba6` |

## 0.15.0 beta - Polish

- Target-monitor dictation pill: shows the recording pill on whichever monitor the user is typing on instead of always using the primary monitor.
- Sharper pill visualizer: renders even visualizer bar widths across monitors with different DPI scaling.
- Smarter contextual capitalization: fixes a per-app style leak and corrects casing in empty and Chromium text boxes.
- Cleaner casual injection: skips a clipboard sniff that could corrupt output in the Very Casual profile.
- Sharper cleanup intensity: tightens Verbatim, Light, Medium, and Direct cleanup contracts.
- Native update notifications: surfaces new versions inside the app and supports in-place installs.
- Hardened macOS reliability: uses `RegisterEventHotKey`, stable code signing, and more reliable paste behavior.
- Slimmed backend: moved to backend-owned settings, trimmed dependencies, hardened logging, and split oversized modules.

Installer hashes:

| File | SHA-256 |
| --- | --- |
| `Verenu_0.15.0_Apple_Silicon.dmg` | `e3e02168ffe50eb9b62fa71f7bef75c592686d4544bcdd137f5ec5fed3d1aeba` |
| `Verenu_0.15.0_Intel.dmg` | `f66b6135b33bac9c07149e82fe8928f2b17b80c8d71244b540f1e42e196e144c` |
| `Verenu_0.15.0_x64-setup.exe` | `806375b6d295a0e4a47c1c0efa4a9e4c2b8c75ad7549d3fa0c6a0acf4c7bdab4` |
| `Verenu_0.15.0_x64_en-US.msi` | `b6cd8cf038cbb8b999e3b043f799ed1e504958eaa704ad41dbf305674459f3f6` |

## 0.14.1 beta - macOS Installer Fix

- Rebuilt macOS installers with ad-hoc code signing so the app bundle has a valid structural signature on Apple Silicon and Intel Macs.
- Bumped Verenu to `0.14.1`.
- Enabled Tauri ad-hoc macOS signing with `signingIdentity: "-"`.
- Updated the installer workflow to derive DMG filenames from `package.json`.
- Added CI verification that mounts each macOS DMG and runs `codesign --verify --deep --strict --verbose=4`.
- Confirmed both macOS CI builds report `Signature=adhoc`.

Installer hashes:

| File | SHA-256 |
| --- | --- |
| `Verenu_0.14.1_Apple_Silicon.dmg` | `C26886D38C3E686118D43165C061177092064CE6CD6FEF2B417BD5FBC7B74B97` |
| `Verenu_0.14.1_Intel.dmg` | `F451FA4E0B41A61610354215B8ADDE0A6133771AA84630F6791740DD70BFC028` |
| `Verenu_0.14.1_x64-setup.exe` | `5D2A5E99AC4D0CA03036F6EE39C6477F65821881D88CA1724159AF3967` |
| `Verenu_0.14.1_x64_en-US.msi` | `546F1F3A4436649A51C6F5753FF6D95AED3E197E1EC17F77B2EB1B220E94DC21` |

## 0.14.0 beta - UI Refresh

- Modular setup wizard: refactored first-run setup into focused per-step components.
- Reorganized settings: subdivided settings into labeled subgroups with setup wizard toggles.
- Streamlined API keys row: Save and Clear now flip inline with status feedback and accurate Gemini model listings.
- Automatic Caps Lock detection: adjusts dictation casing when Caps Lock is active.
- Full-screen cleanup prompt editor: added a dedicated modal with stronger injection handling.
- Per-model cleanup prompt templates: added provider-specific templates, a refusal guard, and an Advanced Models UI.
- Redesigned pill error display: matched the in-app error toast styling.
- Virtualized history list: improves scrolling performance for long histories.
- History retention enforcement: enforces configured retention windows and confirms deletion of older entries.
- Fixed UI rough edges: hands-free pill flicker, scrollbar alignment, and history retention dropdown ellipsis during animation.
- Hardened auto-update and autostart reliability with safer DB backup, async I/O changes, Windows autostart registry fixes, and backend module splits.

## 0.13.0 beta - Verenu

- Per-app cleanup intensity: app mappings can override global Verbatim, Light, Medium, or Direct cleanup intensity.
- Smarter auto-learn promotion: distinctive corrections can promote after one high-confidence session, while everyday-word corrections stay safer and contextual.
- Database self-healing: repairs installs left with a missing column after interrupted migrations.
- Hardened data migration, snippet usage tracking, and SQLite WAL preservation across updates.
- Removed the last Open Flow to Verenu transition code.
- Added the Data & Privacy documentation for local storage and provider data flow.

## 0.12.1 beta - Verenu Transition

- Forward-compatible update checks: checks both Open Flow and upcoming Verenu release sources so updates and About links keep working through the rename.

## 0.12.0 beta - macOS

- JSON backup import and export for settings, dictionary entries, and snippets.
- Secure macOS API key storage using native Keychain APIs.
- Two-phase microphone calibration for normal speech and whispering.
- Advanced snippet triggering with comma-separated triggers, punctuation-tolerant matching, and cache isolation.
- macOS permissions overhaul with visual status rows, Keychain checks, and polling.
- Self-injection detection with clipboard fallback when the app itself has focus.
- Contextual capitalization hardening using Windows UI Automation and macOS process hints.
- Optimistic UI updates for dictionary and snippet interactions using atomic SQLite returning statements.
- All-in-one test runner with a unified harness and mock provider support.

## 0.11.0 beta - Polish

- Transcription retry from Home: failed transcriptions can be rerun from history.
- Encrypted API key storage with Windows Credential Manager.
- Model fallback reliability: fallback chains try all configured fallback models in order.
- Pipeline feedback improvements for quality-gate rejections and API key errors.
- Model settings UX redesign with clearer fallback controls and labels.
- Dictionary and snippet limit UX with counters and nudges.
- Injection behavior refinements for contextual capitalization and auto-spacing.
- Offline and settings UI polish.
- Corrected WPM metrics to use raw transcription word counts.

## 0.10.0 beta - Local-First AI Dictation

- Automatic microphone gain calibration during setup and from Settings.
- Smart output rejection: deleting dictated text shortly after injection prunes stale cleanup cache and related auto-learn substitutions.
- Developer mode with verbose pipeline logs, downloadable session logs, and Force Setup On Launch.
- Onboarding improvements with restored appearance selection and no-scroll layout.
- Snippet inspector polish for modal height, overflow, and long previews.
- Auto-learn reliability hardening with stable-text gates, session deduplication, and tighter candidate filtering.
- Numeric cache normalization so numeric and written forms share cache keys.
- Profanity handling precedence fix across cleanup intensity and tone.
- Dictionary input clamping with code-point-safe truncation.
- Unified scrollbar styling across scrollable surfaces.

## 0.9.0 beta - Caching

- Local cleanup cache for repeated transcription cleanup responses.
- Cache key normalization across punctuation, casing, and trailing periods.
- Settings reorganization: moved core behavior, API fallback, auto-learn, Audio, and Apps into clearer locations.
- Auto-learn hardening with per-session stable text gates, within-session deduplication, and tighter candidate filtering.
- App mappings search fixes and scrollbar polish.
- Auto-learn regression matrix with JSON fixtures and a PowerShell harness.

## 0.8.0 beta - Local-First AI Dictation

- Spoken language selector for better non-English transcription accuracy.
- Silent auto-update without console flash or PowerShell execution-policy prompts.
- Pre-update SQLite database backup.
- App mappings redesign with a dedicated editor component.
- Dynamic theme-aware tray icon.
- CI and dependency automation with GitHub Actions and Dependabot.

## 0.7.0 beta - Local-First AI Dictation

- Contextual capitalization that can inspect text before the cursor and lowercase mid-sentence dictation.
- Voice input for dictionary and snippet fields.
- Smarter auto-learn detection using anchored spans, better word alignment, duplicate-session guards, and safer promotion rules.
- Relevant dictionary prompting so cleanup prompts prioritize matching dictionary entries.
- Manual update controls in About and a home update banner.
- Offline awareness with connectivity checks and a home-screen indicator.
- Pipeline hardening across transcription, cleanup, snippets, dictionary substitution, and injection.
- Audio reliability improvements with reduced buffer churn and hardened mono mixing.
- Database migration cleanup with `user_version` gating and safer SQLite lock handling.
- Theme system cleanup in `theme.css`.
- Expanded Rust unit and Playwright smoke test coverage.

## 0.6.0 beta - Local-First AI Dictation

- Redesigned setup and quick settings layout with a wider two-column grid.
- Stronger prompt injection protection with strict `<raw_dictation>` tag isolation.
- Unified quota error handling for API fallback behavior.
- Enhanced auto-learn dictionary with Windows UI Automation COM guards, fallbacks, and a longer monitor window.
- Inline audio transcription request support.
- Clipboard and hotkey hardening for Windows Unicode handling and registration failure paths.
- Robust update parsing for normalized release tags and comparisons.

## 0.5.0 beta - Local-First AI Dictation

- In-app update checks and one-click install.
- Microphone gain control with adjustable boost for quiet microphones.
- Dictionary substitution fixes for empty patterns and UTF-8 mixed-case behavior.
- Snippet period deduplication fix.
- Pill UI processing animation upgrade.

## 0.4.2 beta - Local-First AI Dictation

- Initial public Open Flow beta release notes.
- Windows desktop dictation app with hold-to-record hotkey, multiple AI providers, real-time recording indicator, cleanup profiles, clipboard injection, snippets, transcription history, settings, themes, and local-first storage.

## Related Docs

<p align="center">
  <a href="RELEASE.md"><img alt="Release Process" src="https://img.shields.io/badge/Release-Process-c44632"></a>
  <a href="README.md"><img alt="Docs Index" src="https://img.shields.io/badge/Docs-Index-5b554a"></a>
  <a href="../installers/README.md"><img alt="Installers" src="https://img.shields.io/badge/Installers-Layout-7e7266"></a>
</p>
