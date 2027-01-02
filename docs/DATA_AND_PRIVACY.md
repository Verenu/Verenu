# Verenu Data And Privacy

This document explains what Verenu keeps on device, what it sends off device, and what it does not do.

## Core Principles

- Verenu's own server (`api.verenu.com`) serves public app metadata such as provider status and notices, and records terms acceptance. It never receives your dictated audio, transcripts, API keys, or history.
- Desktop and Android builds may include optional pseudonymous product
  analytics when the build is configured with the public PostHog ingestion
  token; this is limited to explicit
  aggregate events and is described below.
- Your dictated audio and text either stay on your machine or go directly to the AI providers you configure — never through a Verenu server.
- Safety defaults beat convenience. An update is installed only after its download matches the published SHA256 checksum.

## What Stays On Device

### API keys

- Windows: stored in Windows Credential Manager
- macOS: stored in Keychain
- Linux: stored through Freedesktop Secret Service (GNOME Keyring/KWallet)
- Custom provider keys use separate credential-store entries identified by a stable provider UUID. Renaming a provider keeps its key. Removing a provider deletes its key.
- Legacy plaintext storage is migrated away from older formats where possible

### App data

Stored locally in app storage and SQLite:

- Settings
- Provider and model preferences
- Custom provider definitions, including base URLs, task-specific model IDs, and non-secret request options. Definitions are included in settings backups; their API keys are not. Custom definitions are device-local and do not participate in LAN settings sync.
- Context groups, their app/website targets, per-context tone/cleanup overrides, vocabulary, and snippets
- Transcription history
- For each dictation you delete, its random ID and how many words it had, without any text, app, or time. Your all-time word count needs them, so that it goes down once and by the same number on each of your devices. Paired devices send them to each other, encrypted, and they are included in backups. Dictations that Verenu cleans up by itself are not listed.
- For each paired device: its name, certificate fingerprint, public keys, and up to 12 network addresses where it can be reached. Paired devices tell each other their own addresses in your networks and in Tailscale, encrypted, and nobody else. Your dictations and Contexts travel directly between your devices, encrypted, and never through a Verenu server.
- Which of your paired devices know each other. A device tells each of its paired devices the names and random IDs of its other ones, encrypted, so that you can link two of them without a code. This starts by itself when you have three or more devices. Only after you agree on both devices does the one in the middle also pass on their public key fingerprints and network addresses. It never passes on private keys, and only tells devices it is paired with. Open requests are stored on the three devices for at most seven days. To avoid sending history twice, two newly paired devices also compare checksums of the times and random IDs of their changes, directly and encrypted.
- What other devices on your network can see. While **Settings > Sync** is open, Verenu shows this device's name, a random ID, its sync port, and its Tailscale address if it has one, so that you can pair. At any other time it shows none of that and refuses to pair. Until you pair a device, it then sends nothing at all. With a paired device, Verenu asks the network who else uses Verenu, without saying who is asking. If no known address of a paired device answers, it also sends a small encrypted packet to the local network that only that device can read. From these packets, others can tell that something at this network address uses Verenu, but not whose device it is or what it is called. Verenu keeps listening on its sync port, and somebody who scans ports and connects there can read the random ID. To limit how often a network address may connect or try to pair, Verenu counts that in memory, for at most 256 entries, and never saves it.
- How far a big sync is. If a device has much more to sync than normal, Verenu stores for each paired device how many changes are left, when that sync began, and when it told you about it. The two devices tell each other that number, encrypted. The notification names the other device and never contains anything from your dictations.
- Your device's name, taken from the system until you type one under **Settings > Sync**. Your paired devices get it, encrypted.
- The names and icons of apps that only another paired device has (`app-badges/` under the app data directory), at most 300 small files. Your devices ask each other for them directly, by the ID that a dictation, Context, or synced app already carries. A paired device can ask whether an app is installed on this one. They are not in the database or in backups.
- When available, the hostname of the browser page active at the start of a dictation is stored with that history entry. Full URLs, paths and query strings are not stored as website metadata. Detection can be unavailable; older entries are not inferred. In Ardia, Verenu compares the titles of the browser's windows in memory to find the tab in front, and then drops them. It reads the address only up to the end of the hostname, and never from a private window. If the tab goes to another page at that very moment, a few characters of the new address can be read, and are dropped at once. This hostname follows history retention, backup and device sync.
- An optional metadata-only agent failure journal. It is off by default and
  stores daily UTC counts, fixed subsystem/category labels, and diagnostic
  fingerprints for up to 365 calendar days, including today. It has no history
  backfill and stores no error messages, prompts, transcripts, paths, model
  names, or credentials. Disabling it clears its rows logically; it does not
  promise secure erasure of backups or disk blocks. See [Agent control](AGENT_CONTROL.md).
- Auto-learn events and candidate data
- Update-dismiss state
- Safety copies of the database (`update-backups/` under the app data directory): a full copy, including your dictations, made before a new version changes how data is stored. Only your user account can read the folder on macOS and Linux. The newest copy is kept for 7 days, or as long as your history if that is shorter. Deleting a dictation from history also deletes these copies, right away on this device, and within about 15 minutes while Verenu runs when another synced device deleted it. A database set aside by **Restore my data** is kept there for the same time.
- A short-lived dictation failover spool (`dictation-failover/` under the app data directory): in-progress audio so a crash or reboot can offer Continue. Deleted after history is saved, on dismiss, or after 24 hours. Not included in backups.

### Cleanup cache

Privacy settings can disable persistent cleanup caching and clear its stored
results. Caching is enabled by default and stores cleaned text locally in SQLite.
Keys are versioned SHA-256 hashes of exact input and cleanup configuration;
readable raw transcripts are not stored as keys. Hashes do not encrypt the
cleaned text or make predictable inputs anonymous.

Paired devices exchange cached cleaned text over authenticated, hop-by-hop TLS
connections. Disabling caching clears this device's cache and stops it storing
or forwarding cached results. It does not erase copies already sent to peers.
Rejection records, including cache-key hashes, still travel through disabled
devices to help remove rejected results elsewhere. The setting stays local to
each device.

Results expire after two days without reuse or seven days from creation,
whichever comes first, including snippet results. The cache is limited to 2,000
entries and 16 MiB of key/output text. The displayed size measures that text,
not the SQLite file. Clearing removes cache rows; it does not promise secure
erasure of database pages or delete transcription history.

Reuse and provider-duration counters stay in process memory and reset on app
restart. They contain no dictated text and are not sent as analytics.

### Dictation archive

A developer option, off by default, keeps a full record of every dictation in
`dictation-archive/` under the app data directory. While it is on, each record
holds the speech provider's transcript, the raw transcript as history saves it,
the inputs used to build the cleanup prompt, the exact
request bodies sent to cleanup models and their replies, the models and
providers, the settings that change the prompt, the app and Context, the output,
timings, and errors. Failed dictations, and ones cancelled while processing, are
recorded too. A recording cancelled before it was transcribed is not, unless you
resume it. A second
switch, also off by default, keeps a WAV copy of the audio.

- The archive ignores History retention. Records stay until you delete the
  archive, delete the matching history entry, or use "Delete my data".
- Turning the option off stops new records, drops any that are still being
  processed, and keeps existing ones.
- Turning it on copies existing history into the archive. Imported records list
  the fields that history never stored under `missing`; nothing is inferred.
- It is a separate database. Sync, Verenu backups, diagnostics, and analytics
  never read it. Whole-disk and operating system backups can still copy it.
- API keys are not part of a request body. Verenu also replaces the keys in use,
  and any field named like a credential, before writing a record. A key shorter
  than eight characters is treated as a placeholder and removed from error
  messages only. A password or
  key that you dictate aloud is ordinary transcript text and is kept.
- Clipboard text inserted into a dictation is replaced by a marker, as in
  history. It is not sent to cleanup models or recorded.
- Dictation into Verenu's own fields runs no cleanup and is not recorded.
- Export writes readable text, and audio if kept, to your Downloads folder.
- Benchmark labels, including the text you write, are stored in the archive and
  deleted with their dictation. The benchmark command sends labelled dictations to
  the providers you name, only when you add `--send`. See
  [Cleanup prompt benchmark](PROMPT_BENCHMARK.md).

### Text around the cursor

To choose spaces and capitals, Verenu reads the text next to the cursor right
before it pastes, and drops it afterwards. It keeps up to 200 bytes of what it
inserted last in each of up to eight windows, in memory only and for at most two
hours, for apps that hide their text. After a paste it also asks the system
whether the keyboard or mouse was used, not which keys. To recognize a search
box, it also reads the field's role, name, and placeholder. None of this is
logged, stored, or sent. Nothing from a password field is kept.

### Logs

- Recent logs stay local unless you explicitly export them.
- Redacted session logs are written automatically to `logs/` under the app
  data directory. Each launch starts fresh files. Files are retained for up to
  30 days within a 256 MiB budget; low disk space pauses persistence. See
  [session log locations and limits](TROUBLESHOOTING.md#session-logs-for-agents).
- Exported logs are created only when you trigger that action.
- Unlocking Developer mode does not enable verbose logging by itself.
- Verbose logging must be enabled explicitly from the Developer panel.

Verenu's own log messages leave out dictated text, with verbose logging on or off. When a provider's error answer repeats a transcript or prompt, the logs and error messages leave that answer out.

Current logging paths are intended to use redacted metadata rather than raw private content. That means counts, ids, model names, app identifiers, filenames, and redacted path labels are preferred over dictated text, prompt bodies, raw dictionary terms, raw snippet expansions, or full local paths.

Even with that hardening, log exports can still contain sensitive operational detail. Do not share them casually.

### Dictation for other apps

Another app can ask to use Verenu's dictation. Nothing is allowed until you
approve that app, and it gets one permission: start a recording and receive the
text of it. It cannot read history, settings, Contexts, keys, or the clipboard.
Audio is handled by the models you chose for your own dictation, and the entry
is saved in your history. The app decides what it does with the text.

Verenu stores the app's name, its permission, when you approved it, when it last
used it, and a hash of its access token in `agent-grants.db`. The pill names the
app while it records. For an app inside your browser, it can show the website that
the app says it records for. Remove an app under **Settings > Integrations**; that also
cancels its recording. If the app disappears, Verenu closes the microphone
within about 15 seconds. Web pages cannot use this. An app that runs inside your
browser can ask only after you add its ID under **Browser apps**. Verenu then adds a
small file to each supported browser it finds (on Windows, a registry entry), and
removes it when the list is empty. See [Use Verenu dictation in your app](DICTATION_API.md).

### Optional local agent control

Desktop builds offer a local agent API on `127.0.0.1`. An agent must request
access and the user must approve the matching code in Verenu. Approval grants
access for one hour or until the app closes. On Linux and macOS, an agent can
instead request long-term access that lasts until you revoke it. Settings >
Privacy can revoke access at any time. Verenu keeps approved grant hashes in memory, and the agent keeps its
grant in a private session file. Scripted launches can instead provide an
explicit bearer grant and port. A local process holding a grant can read app settings (including
prompt and custom-provider configuration), Contexts, the current redacted
diagnostics snapshot, and retained history, and can change allowlisted settings,
Contexts, vocabulary, snippets, sub-apps and sync configuration. It can replace
or delete API keys in the native credential store but cannot read them back.
The grant is not a boundary against a malicious process running as the same OS
user, which may be able to inspect process environments or access app data.
History text is returned only when the caller explicitly requests it.
The diagnostics permission never returns dictated text. Its answers are built from
numbers, flags, fixed labels, app identifiers, and provider and model names. Verenu keeps the outcome,
timings and applied settings of the last 100 dictations in memory for it, without
text, until the app closes. The API
has no credential-read, arbitrary SQL,
shell, or text-injection operation. Recording needs its own dictation permission. Requests stay on the device;
the prompt-test operation can make the same provider request as the app and
send its test prompt to the configured provider. See [Agent control](AGENT_CONTROL.md)
for installation, access, bounds, and retention details.

### Backups

Manual export and import stay local unless you choose to move the file elsewhere.

Current backup export includes:

- Settings
- Context groups, app/website targets, context assignments, context-specific
  vocabulary and AutoLearn correction mappings, and snippets
- Retained transcription history, including raw and cleaned text, timestamps,
  Contexts, and provider usage records. The backup file is sensitive.
- Lifetime, daily, Context, hourly and provider Insights, including summaries
  retained after history is pruned. Import deduplicates retained records by UUID.
  Historical summaries do not identify individual dictations; overlapping
  summaries are reconciled conservatively and reported when uncertain, so some
  totals can be incomplete. Imported history remains subject to retention.
  Per-device counter IDs are included to reconcile totals with LAN sync without
  counting the same device twice. Pairing credentials and certificates are not
  transferred. If a source device has no counter identity, its aggregate totals
  cannot safely be merged and the import report flags the limitation. Older
  backup versions contain only an unidentifiable total; their settings and
  library still import, but that total cannot safely be restored.

After history retention removes transcript text, Verenu keeps a numeric
receipt for each dictation and provider call. These receipts contain an event
identifier, calendar bucket, Context, and usage measurements so that backups
and LAN sync can recognize activity already counted on another device. They do
not contain transcript text, prompts, audio, or application names. Older sync
peers do not understand receipts. A fresh sync snapshot is requested when a
peer upgrades, so it can receive activity it missed on the older version.
History with ambiguous older statistics syncs separately, so its text remains
available without counting its uncertain contribution twice. Incoming history
outside the receiving device's retention period is kept as a text-free receipt.

Short-lived AutoLearn candidate/pending evidence is intentionally local-only
and is not exported or synchronized. Pending correction evidence expires after
30 days. Persistent promoted mappings retain their originating Context during
backup restore and LAN sync.

Backups exclude API keys, device pairing credentials, local microphone
and secondary shortcut selections, downloaded models, temporary caches, pending learning
evidence, the device's opt-in diagnostic failure journal, and the in-progress
audio spool. They also exclude sync cursors and logs, unresolved sync
dependencies, cached provider pricing, and seeded-default bookkeeping. These
are credentials, device-local diagnostics or sync state, replaceable cache
entries, or transient data. App targets are matched to installed apps on the
destination; weak, ambiguous, or conflicting matches are left out and
reported.

Import and restore paths validate supported setting values and reject oversized prompt overrides, snippet bodies, and unsupported context-target values instead of silently accepting junk. Legacy app-mapping exports remain supported for migration.

## What Leaves Your Device

### Audio

When you finish a dictation, Verenu either transcribes audio locally or sends recorded audio to the transcription provider you selected.

That can be:

- A local model, such as Parakeet V3
- Groq
- OpenAI
- Google
- AssemblyAI
- OpenRouter, which forwards the audio to the speech model you choose there
- xAI
- A custom endpoint you added

If transcription is local, audio stays on the device after the model download.

Groq, OpenAI, Google, AssemblyAI, xAI, and the OpenAI, Google, and xAI models on OpenRouter get the recording as FLAC. It holds exactly the same sound as WAV in about half the bytes. Every other service gets WAV.

While you record, Verenu already opens the connection to your first transcription service and your first cleanup service, so a weak signal costs less waiting afterwards. That request is empty. It carries no audio, no text, and no API key, but the service can see that your device connected, even if you cancel the recording. It is not sent for local models, custom endpoints, or a recording shorter than 0.4 seconds, and not to a cleanup service when the current context group does not use one.

With OpenAI's `gpt-transcribe`, Verenu also sends up to 100 vocabulary words from the current context group and Everywhere, so the model can recognize them. AssemblyAI gets the same kind of list, with up to 100 words for `universal-3-6-pro`, up to 1,000 for `assemblyai-stt-3-7`, and up to 200 for `universal-2`. Other cloud transcription requests do not include vocabulary.

`universal-3-6-pro` uses AssemblyAI's Sync API at `sync.assemblyai.com`. AssemblyAI says it keeps no audio or transcripts from it when your account has opted out of model training. The other two models use the recorded API at `api.assemblyai.com`, which stores transcripts for a time that you can set in your AssemblyAI account. Verenu sends a recording there too when Sync does not take it or fails: over 20 minutes, in a language it does not know, or after an error other than a wrong key. See [AssemblyAI's retention rules](https://www.assemblyai.com/docs/data-retention-and-model-training).

### Text sent to cleanup models

After transcription, Verenu can send text to a cleanup model so it can:

- remove filler words
- fix punctuation
- apply formatting rules
- apply context instructions, vocabulary, and snippet instructions
- apply tone or cleanup intensity

That means raw transcription text leaves your device when cleanup is enabled, including when transcription itself ran locally.

With Dual model transcription enabled, the same audio may be sent to two or more providers from the configured transcription chain until two candidates succeed. Both successful candidates are then sent to the selected cleanup provider. Failed candidates do not fail a successful transcription.

### Optional context

Depending on your settings and the feature being used, Verenu may also send:

- context tone and cleanup settings
- context instructions, vocabulary, and snippet instructions
- selected model metadata

### Terms acceptance

When you accept the terms, Verenu sends a random install ID, the accepted Terms
and Privacy versions, and the acceptance time to `api.verenu.com`. **Settings >
Privacy > Delete my data** asks the server to delete that record. This is on
`master` and is not in 0.21.0 beta.

### Update checks and downloads

Verenu reads the public release feed on github.com, the address of the latest release, and the checksum list of a newer release. It asks by itself at most every 6 hours, and when you press **Check for updates**. It keeps the newest version number it found in its settings file, so opening Verenu again does not ask again. Paired devices tell each other the newest version number and when they asked, over the encrypted link, so one request serves all of them. Each device still gets the address, file, and checksum of an update from GitHub itself. If GitHub says that your network asks too often, Verenu tells you when to try again and stops asking by itself until then. On Android it also does this about once a day while the app is closed, if notifications are allowed.

That request does not include your dictated text, history, snippets, or API keys.

The release feed and the public model lists from OpenRouter, models.dev, and GitHub are kept in a `lists/` folder in the app data directory. When Verenu asks for one again, it sends the version mark that came with its copy, so the service can answer that nothing changed.

Verenu installs an update only after you press **Update Verenu** and only when the download matches the SHA256 checksum of the official release. On Windows it runs the setup program from a new folder of its own, and checks it again right before that. On macOS it replaces the app only when the new one meets the signing requirement of the one that is running. In all other cases it opens the published GitHub asset for you to install.

After an update, the app reads the release notes from GitHub once to show what is new.

### T3 Code skills

Settings > Integrations can pair with a T3 Code environment using its existing
pairing link. The bearer credential stays in the native credential store. Verenu
stores the connection address, environment identity, provider/workspace catalogs,
skill names and descriptions, and refresh timestamps locally. Connection data and
credentials are excluded from backup exports and LAN sync; the Context opt-out
preference is included.

Verenu refreshes metadata daily while running, with a manual **Pull now** action.
The last imported catalog remains available offline until a successful pull
replaces it or you disconnect. Credential expiry and failed pulls require
reconnecting to refresh, but do not erase saved skills. A failed pull from a
changed environment retains the previously paired environment's catalog.
Public addresses require HTTPS. Localhost, private LAN, and Tailscale addresses
can use HTTP. Tailscale is optional. Pairing needs T3 Code 0.1.16 or newer.

Verenu combines all imported provider/workspace catalogs into one shared skill
list, deduplicated by name. No workspace selection is required. Skills turned
off in T3's settings are left out, unless a T3 project turns them back on. Skills
whose names T3 cannot recognize in a message are left out too. Only dictation
captured in the T3 desktop app receives this list.
With cleanup enabled, only skill identifiers are sent to the configured
cleanup provider as matching evidence. Descriptions remain local for browsing;
skill bodies are never downloaded. Clear
requests to invoke a known skill can become `$skill-name`. The cleanup model
chooses the closest confidently matching exact name from the full imported list
and abstains when the request is unclear; ordinary speech and references that
are quoted, negated, or discussed should not add a skill token. The output guard
rejects newly invented identifiers while preserving existing dollar tokens and
spoken environment-variable references. Skills are treated as shared across T3
conversations; pairing does not identify the active conversation.
Browser-hosted T3 windows are not detected as desktop T3 targets.

Pairing also asks T3 for permission to change its settings, which Verenu uses
only to keep T3's shared dictionary up to date. Verenu writes dictionary
terms effective in the Context assigned to the T3 app (including Everywhere) and
their mistranscription values into that environment's shared dictionary
(the environment decides who can read it), replacing only the entries Verenu
wrote before. Entries added or edited in T3 are preserved when they do not
race with a sync, and Verenu stops at T3's 100-entry limit. T3's settings API
replaces the entire list and has no conditional update, so simultaneous T3
edits can race with a sync. Terms are re-sent when your dictionary changes and
at least daily while Verenu runs. The app-level Context applies to the whole
paired environment; window-specific rules do not change it. If T3 app targets
belong to different Contexts, sharing stops until they are assigned to one
Context. Local ownership and recovery records are excluded from backups and
LAN sync. Disconnecting leaves the entries in T3 and retains their ownership
for a later reconnection to that environment. Older pairings that recorded only
term names cannot safely establish ownership of existing entries, so those
entries remain in T3 until removed there. Pairings without settings access
keep working for skills and show a prompt to reconnect. T3's pairing API does
not expose its per-device cleanup instructions or a snippet expansion library,
so Verenu cannot sync those through the pairing.

Skill conversion requires a working cleanup provider. If all cleanup providers
fail, Verenu preserves the transcript without adding skill mentions. Default
logs record whether a T3 catalog was captured and attached, without skill names
or dictated text.

### GitHub contribution insights

Insights can optionally compare dictated words with the contribution calendar
shown on a public GitHub profile. This is off until you enter a GitHub username.
Verenu sends that username and a date range to GitHub's public profile page
without credentials. The calendar can include anonymized private contribution
counts only when the profile owner has enabled **Show private contributions**
on GitHub. Those counts do not identify private repositories or reveal their
names. No dictated text or local Context information is sent. Verenu stores the
username and up to 90 days of daily counts locally; commit messages and
repository names are neither stored nor returned to the UI.

If GitHub sends a profile calendar that Verenu cannot read or that does not
cover the requested dates, Insights falls back to GitHub's public commit-search API. That source can miss
activity outside GitHub's public index and is limited to 1,000 results. Partial
search results preserve returned counts as incomplete values and leave days
without indexed results unknown. The UI labels this source **Public commits**.
Counts refresh automatically once an hour while the app is running, and
cached counts remain available when GitHub cannot be reached with their source
label intact. Paired devices share the username, so you enter it once.
One of them asks GitHub and sends the others the daily counts over the encrypted
link. A GitHub login is never sent to them.
Disconnecting removes the username and the counts on every paired device. Both
are excluded from settings exports.

Settings > Integrations can suggest the active GitHub CLI username, or an
explicit global `github.user` Git setting. The CLI authenticates its own request
to GitHub; Verenu receives only the username and never reads its credentials.
Suggestions do not connect an account until you choose Connect GitHub.

#### Signing in with GitHub

Signing in is optional. It lets the graph count private contributions. If your
GitHub profile already shows private contributions, your username is enough.

**What Verenu gets.** Verenu asks GitHub for two permissions. `read:user` lets it
read your profile information. That includes how many private repositories you
have and whether two-factor authentication is on. It does not include code, and
Verenu cannot change anything. `offline_access` makes the login expire: an access
token works for 8 hours, and a refresh token stops working after 6 months without
use. Verenu refuses a login that is wider than this or that does not expire.

**What Verenu reads.** One request asks for your account number, your username,
and a date and a count for each of the last 90 days. It never asks for repository
names or commits. If an organization blocks Verenu, GitHub may leave its work out.

**Where the login is.** Verenu keeps it in the secret store of your system:
Windows Credential Manager, macOS Keychain, Linux Secret Service, or encrypted
with the Android Keystore. There is no other place. If the store is missing or
locked, you cannot sign in. With KeePassXC, the login is in the database that was
open in front when you signed in, and Verenu only notices that it is locked while
it is in front. The login is not in `settings.json`, the database,
logs, backups, or settings exports, and it is not sent to paired devices,
analytics, agents, or other apps. `settings.json` has the account name, and why
the last sign-in ended. The login goes only to `api.github.com` and to
`github.com/login/oauth/access_token`. Updates never use it.

**Where the counts are.** The daily counts are in `settings.json`, like public
counts, but marked as private. Verenu never sends them to paired devices and
leaves them out of exports and backups. Private work only shows on devices where
you sign in. Your other devices keep reading the public calendar.

**How it ends.** When you sign out, Verenu deletes the login and the private
counts from this device. Then it asks GitHub to cancel the login. GitHub only says
that it accepted the request, not that it is done, and it may send you a message.
If GitHub cannot be reached, Verenu says so and links to GitHub's page for
removing Verenu. The same happens when the GitHub username is changed or cleared,
here or on a paired device. Your username stays when you sign out.

**Delete my data** signs you out first. If GitHub does not confirm that the login
is canceled, Verenu tells you and links to GitHub's page before it deletes
anything, and you can go on anyway. If the login cannot be removed from the
password store, nothing is deleted until you unlock the store. Quitting waits up to 10 seconds for a login
that GitHub is sending at that moment.

**What Verenu cannot cancel.** If Verenu crashes, is ended by the system, or loses
the connection while GitHub sends a new login, nobody on this device knows that
login. If a password store loses a login, Verenu cannot cancel it either. An older
Verenu without this sign-in does not know about the login: **Delete my data**
there leaves it in the password store. Verenu cancels and removes it the next time
you sign in or delete your data with a version that has the sign-in. In all of
these cases you can remove Verenu on GitHub's page under **Settings >
Applications**.

**What stays risky.**

- On Windows and Linux, other programs that run as your user can read the secret
  store, and with it this login.
- Verenu is open source, and its app ID at GitHub is public. Anybody can create a
  sign-in code in Verenu's name and send it to you. Only enter a code that Verenu
  shows you right now, on your own device.
- Whoever controls your unlocked device can use what the login allows.

### Context website checks

When you attach a website to a context group, Verenu resolves the domain over DNS before accepting it, so a typo can't create a website target that will never match anything. This is a plain DNS lookup, not an HTTP request — it does not fetch the site, send cookies, or reveal your IP to the site owner beyond what any DNS resolution already does. Nothing about your dictation, history, or other settings is included; only the domain you typed leaves your device, to your configured DNS resolver.

### Website favicons

To show a real site icon next to a website context target (in the sidebar and on the context page), Verenu asks Google's public favicon service for that site's icon. Only the bare hostname you attached (for example `mail.google.com`) is sent — never a full URL, path, dictation, history, or API key — and the site itself is never contacted.

Each hostname is requested at most once: the result is cached on disk under the app data directory, including the "this site has no icon" outcome, so the icon is not re-fetched when the sidebar rerenders, you switch pages, or you restart the app. If the lookup fails, the row falls back to a generic globe glyph.

### Connectivity check

Verenu first reads the operating system's network state. Windows uses the Network List Manager and macOS checks route reachability. These checks do not send traffic.

If a real provider or Verenu service request fails, Verenu can run a short active probe to distinguish a local connection problem from a provider outage. When service checks are enabled, it checks Verenu's health endpoint first, then uses `www.google.com` as an independent second check. This probe is limited to the failure path and carries no dictated text, history, snippets, or API keys.

### Provider status checks

Verenu periodically asks `api.verenu.com` for the operating status of the transcription and cleanup providers you have selected:

- Settings → Privacy includes **Allow Verenu service checks**, enabled by default. Turn it off to stop these background requests. Verenu clears the in-memory status and health results when you disable the setting.
- When the app starts, and then every 30 to 35 minutes, it fetches provider status and the global message. It skips a round if the window is hidden and you have not dictated since the last round, and catches up when you open the window. It shows an in-app banner only if the status API flags a real problem for a provider you have actually selected. A provider reporting `operational` or `unknown` does not trigger a banner, and providers you have not selected never surface regardless of their status.
- Debug builds, dev sessions, tests, and anything run under CI never contact `api.verenu.com`, including for terms records.
- If a transcription or cleanup call fails in a way that looks provider-side (a quota error, or a retryable timeout/429/5xx), Verenu immediately re-checks provider status instead of waiting for the next scheduled poll.

- Once per launch, after you have accepted the terms, it asks `api.verenu.com/v1/legal/versions` which Terms and Privacy Policy versions are current. If newer ones exist, Verenu asks you to review them. A failed check changes nothing. With service checks off, new terms are only noticed after an app update, or when Verenu sends an acceptance and the server refuses it as outdated.

- None of these requests are sent unless you have accepted the current terms. Dictation and cleanup with your own provider keys do not need them.

These are plain GET requests with no request body. They never include your dictated audio, transcripts, history, dictionary, snippets, prompts, or API keys — Verenu's server only ever sends back public status data in response, it does not receive anything from you beyond the bare HTTP request.

### Optional desktop and Android product analytics

Product analytics requires a configured PostHog ingestion token and host.
Every platform uses the same Rust code. Analytics turns on when you accept the
terms and can be turned off during onboarding or in Settings -> Privacy. Nothing
is sent before you accept.

Analytics sends approved usage events, safe settings summaries, and sanitized
failure reports, with the app version, platform, and major OS version. It uses a
persisted random installation ID, session IDs, and per-dictation run IDs. The installation ID allows cross-launch
usage measurement. These IDs are not derived from accounts, hardware, pairing
identity, or user content. Unsent events wait in `analytics_queue.jsonl` in the
app-data folder. Opt-out deletes the installation identity and unsent events and
stops new ones; re-enabling creates a new identity. Events that PostHog already
received stay there under the old random ID, including after "Delete my data".

Dictated audio and text, prompts, clipboard contents, history, vocabulary,
snippets, app/window contents, URLs, credentials, microphone names, and raw
error messages are excluded. A crash report names the Verenu source file and line
where the app failed, such as `src-tauri/src/lib.rs` line 120. It never holds a
path from your device. The [analytics contract](ANALYTICS.md) documents
the exact event allowlists, sanitized Error Tracking fields, transport controls,
identity storage, and opt-out behavior. Analytics is pseudonymous, not
mathematically anonymous.
See [the event contract](ANALYTICS.md) for the complete allowlist.

### Feedback form

**Send feedback** in Settings > About and **Report** beside a failed dictation
open a form in your browser. PostHog hosts the form. Verenu adds two values to
the link: the app version and the operating system name. It does not add dictated
text, audio, API keys, file paths, logs, or the analytics installation ID.
Verenu sends nothing until you choose one of these buttons. Like the other links
that open your browser, they work the same whether product analytics is on or off
and after you skip the terms.

Opening the form tells PostHog that it was viewed. Submitting it sends your
answers. Both include the app version and OS from the link, and technical
details from your browser, such as its version, language, time zone, and screen
size. PostHog receives your IP address to serve the page; the Verenu project is
set to discard it and not to look up a location. The form sets no cookies and
uses a new random ID each time it loads, so responses are not linked to product
analytics. Contact details are optional.

## History Loading

The Home view loads recent transcription history in pages of 100 items by default and can request older pages on demand.

This changes UI loading behavior, not storage location. The full history database still lives on your machine unless you export or delete it.

## What Verenu Does Not Send

`api.verenu.com` is in the product path today (release/update metadata and provider status), but even so, Verenu does not send any of this to that server or any other Verenu-owned server:

- transcription history
- context vocabulary and snippets by default
- local settings backups by default
- analytics events to Verenu-owned servers, optional product events go to the separately configured PostHog host
- user profiles
- payment data

That said, once data is sent to a third-party AI provider, that provider's retention and privacy rules apply. Verenu cannot override that.

## Data Map By Feature

| Feature | Stays local | Leaves device |
| --- | --- | --- |
| Hold-to-record audio capture | audio before release, plus a local crash-recovery spool until the take is saved, dismissed, or 24 hours old | nothing until transcription starts |
| Local transcription + Cleanup Off | audio, transcript, settings, and history | nothing after the model download |
| Local transcription + cloud cleanup | audio, local model, local capture state | transcript text and cleanup context to selected cleanup provider |
| Cloud transcription | local capture state | an empty request to the provider while you record, then audio to selected transcription provider, plus vocabulary words with OpenAI `gpt-transcribe` and AssemblyAI |
| Cleanup | local settings and local cache | raw transcription text and cleanup context to selected cleanup provider |
| Context vocabulary and snippets | SQLite | vocabulary words to OpenAI when it transcribes with `gpt-transcribe` and to AssemblyAI when it transcribes, and cleanup context to the selected cleanup provider |
| Context website check | current app state stays local | the typed domain, via a plain DNS lookup, when you attach a website to a context group |
| Auto-learn | local monitoring data and promoted entries | nothing by default |
| GitHub contributions | username and 90 daily counts | the username and a date range to github.com. After you sign in, the login and a date range to `api.github.com` |
| Update check | newest known version | request for the public release feed and checksums on github.com |
| Connectivity check | current app state stays local | native OS network-state check; a short active probe only after a real request fails |
| Provider status check | current app state stays local | optional periodic GET to `api.verenu.com/v1/provider-status` (every 30 to 35 min, skipped while idle in the tray, plus an immediate recheck after a provider-side pipeline failure) |
| API health check | current app state stays local | on-demand GET to `api.verenu.com/v1/health`; no automatic polling |
| Feedback form | nothing is stored | app version and OS name in the link; your answers and browser details go to PostHog from your browser |
| Terms and privacy version check | the versions you accepted | GET to `api.verenu.com/v1/legal/versions` at launch, retried while it fails, and after a refused acceptance |
| Feedback form | nothing is stored | app version and OS name in the link; your answers and browser details go to PostHog from your browser |
| Export data | backup file on local disk | nothing unless you share the file yourself |
| Logs export | log file on local disk | nothing unless you share the file yourself |
| Optional agent control | settings, Contexts, and explicitly requested history stay in the local app and local caller; the failure journal is opt-in and metadata-only | local loopback only, except when its prompt-test operation calls the configured AI provider |
| Optional desktop/Android product analytics | random installation identity, first-seen version, last-run version, milestone state, first-dictation state, and unsent events | approved events with random installation/session/run IDs and sanitized failure reports; see [contract](ANALYTICS.md) |

## If You Change Privacy Behavior

If you contribute code that changes any of the following, update this file and the README:

- what data leaves the device
- which provider receives what
- what gets stored locally
- backup or export contents
- logging behavior
- new network calls
- updater download or installer behavior
- local transcription model behavior or privacy claims

If you cannot explain the data flow in plain English, the feature is not documented well enough yet.

## Related Docs

<p align="center">
  <a href="PRIVACY_SUMMARY.md"><img alt="Privacy Summary" src="https://img.shields.io/badge/Privacy-Summary-c44632"></a>
  <a href="API_KEYS.md"><img alt="API Keys" src="https://img.shields.io/badge/API-Keys-5b554a"></a>
  <a href="TROUBLESHOOTING.md"><img alt="Troubleshooting" src="https://img.shields.io/badge/Help-Troubleshooting-7e7266"></a>
  <a href="README.md"><img alt="Docs Index" src="https://img.shields.io/badge/Docs-Index-2b2422"></a>
</p>
