# LAN device sync

Verenu pairs devices on the same local network without an account or cloud
server. Discovery uses mDNS. Data travels over TLS, and paired devices verify
the certificate fingerprint recorded during the code-based SPAKE2 exchange.
If discovery fails to start, saved connections continue to sync and Verenu
retries discovery periodically. A device shows itself only while its Sync page is
open, as described in "What strangers on the network see". That advertisement follows
supported LAN interface addresses as they appear and disappear.
LAN and Tailscale routes advertising the same device identity appear as one
device. After pairing, Verenu remembers discovered routes locally and retries
them when another route cannot connect, including when discovery is unavailable.
Device names alone do not identify a device; separate identities with the same
name remain separate.
New pairings also bind remote removal to a fresh pairing identifier, so a
delayed removal cannot delete a later pairing with the same certificate. When a
new pairing includes an older version that does not support this identifier,
remove the device on both sides. Existing legacy pairings retain their current
remote-removal behavior until they are paired again.
The approval wait uses the full three-minute pairing deadline. The responder
only sends pairing confirmation after peer trust and initial settings stamps
are committed together.

## What strangers on the network see

Nothing says who a device is unless its **Settings > Sync** page is open (`nearby.rs`).

- **The page.** While it is on the screen, it tells the Rust side so every ten seconds. Each
  time counts for 30 seconds. A closed page, a hidden window, or a phone app in the background
  ends this at once, and a crash or a reload ends it when the 30 seconds are over.
- **Visible.** Until then, mDNS shows the device's ID, name, address, port, and Tailscale
  address to the local network. Older versions need all of these to pair.
- **Not visible.** The mDNS entry is gone and the device refuses each request to pair, also
  from somebody who knows its address or has its Tailscale details. The other side reads "Open
  Settings > Sync on it, then try again." A pairing whose code is already on the screen goes on
  until its own deadline.
- **Looking around.** Verenu asks mDNS who else is there while the page is open or a device
  is paired. The question holds no name and no ID. A device without a pair whose page is closed
  sends nothing. Paired devices keep looking because older versions are only found
  this way after a change of address, and they still show themselves all the time.
- **The port.** Verenu still listens on its sync port. Somebody who scans ports and connects
  gets the device's certificate, which contains its ID. It does not contain its name.

## Staying paired

A paired device trusts exactly one certificate of this device, and its key is in the
macOS Keychain, the Windows Credential Manager, or, on Linux and Android, a file that
only Verenu's user can read. An update keeps both. `identity.rs` follows these rules:

- A key that cannot be read is never replaced. The system may be locked, someone may have
  chosen Deny, or macOS may see a build that is signed differently. Sync then waits, says
  so, and tries again every 30 seconds. After a Deny it waits for **Try again**, because
  each attempt can bring up the system's question.
- A new key is only made when there is none. If devices are paired, Verenu asks first.
- **Pair again** on a device keeps both sides' data and only replaces the trust. The other
  device cannot be told before that, since nothing can prove who is speaking. It then
  offers the same step.
- The certificate does not expire. Devices compare its fingerprint and not its dates, so
  neither its age nor a wrong clock matters.
- The listener waits up to five seconds for its usual port, which the old version may still
  hold during an update. Saved addresses use that port.
- Builds with another name for the link format use the JSON messages, and builds whose data
  does not fit say which one to update. The pairing stays in both cases.

## Why a sync failed

`failure.rs` holds a fixed set of reasons. Each is set where the failure happens and
travels with the error, and `deviceState.ts` has the message and the step for it. Text from
an error never decides. A device that is off, asleep, or has Verenu closed is offline, not
in trouble, and analytics do not count it. When nothing answers, Verenu says that it cannot
tell a sleeping device from a firewall.

macOS answers "no route to host" at once when Verenu may not use the local network, and
also for some devices that are gone. Verenu then sends one byte to a multicast address. It
needs no other device, so the same answer there means the permission.

## Device names

`names.rs` picks the name until somebody types one in Settings:

| System | Name |
|---|---|
| macOS | The computer name from System Settings |
| Windows | The hostname, or "Windows PC" or "Windows laptop" if the installer made it up, as in `DESKTOP-4F7K2QX` |
| Linux | The pretty hostname, then the hostname without its domain, else "Linux PC" or "Linux laptop" |
| Android | The device name from the settings, then the name it is sold under, then a readable model, else for example "Samsung phone" |

"localhost", ".local", and bare model codes never appear if there is something better.

A name that somebody typed is never changed. Verenu remembers from now on whether it made the
name itself (`sync_made_name`). For a name from an older version it cannot know, so it only
replaces "localhost" and names that are this computer's hostname, with or without an ending
such as ".local".

Paired devices hear a new name over the encrypted line, in one packet, and answer it. The same
name is not told twice while Verenu runs. A version that does not know the packet gets it three
times. Older versions send their name at the start of a session. A pair that only gets through
on a TLS connection keeps the name from pairing.

If two devices have the same name, each is shown with four characters of its ID, such as
"Windows PC (4F2A)". This is only for display. It looks the same on every device.

## What syncs

- Contexts, their styles and instructions, websites, app targets, vocabulary
  and snippet assignments.
- Canonical vocabulary, Context-owned correction mappings, and snippets.
- Sub-app rules and their Context assignments.
- Dictation history and associated API usage records.
- Cleanup cache results, when persistent cleanup caching is enabled on both
  devices. Entries can travel through other paired devices that have caching
  enabled. A rejected result is removed when the rejection reaches a peer.
- Per-device lifetime word and correction counters, and the ID and number of words
  of each dictation somebody deleted. See [Word counts](#word-counts).
- The settings listed in `SYNCABLE_SETTINGS` in
  `src-tauri/src/sync/engine.rs`, including language, cleanup preferences,
  smart spacing and capitalization, and the cleanup prompt.

Provider and model selections, fallback models, and dual transcription stay
local because each device has its own credentials and available local models.
Credentials stay in the OS credential store. Microphone selection, hotkeys,
appearance, permissions, downloaded models, and local history retention do
not sync. A cloud model selection does not transfer its API key. App targets
are matched to apps installed on the receiving device; unmatched targets
retain an unresolved marker for later repair.

## Transfer and merge behavior

### Silencing the other devices

These settings in **Settings > Sync** control this, and all stay on their device:

- **Silence my other devices while I dictate** (`sync_muting_enabled`) makes this device ask.
- **Let my other devices silence this one** (`sync_mute_allowed`) is the consent to be silenced.
- **When silenced** (`sync_pause_media`) picks between pausing and only muting.
  Pausing is the default, and the device that asks knows nothing about it.

The first two are off until a device is paired for the first time. That turns both on, on each side,
and the message about the new pair has the two switches. Pairing the same device again changes
nothing. Older versions had one setting for both directions, and an update copies its
value to the second one.

During recording, Verenu asks reachable paired devices to mute their output. One that does not
allow it says no, and its row on the Sync page shows that until it says yes to a later
dictation. The messages are the same as in older versions. An older device answers with its
single setting, and turns nothing on by itself when it is paired.
This includes LAN discovery and saved Tailscale routes. The recording device's
own audio remains controlled by its separate dictation mute setting.

Mute requests use separate connections authenticated with the pairing certificate
pins. They never enter the content change log or replay after reconnecting.
Stopping, cancelling, opting out, or removing a peer releases its mute. If a
connection stalls, its lease expires after four seconds without a heartbeat.
Overlapping recordings retain independent mute ownership until all have ended.
Already muted output stays muted, and restoration targets the original output
device on desktop. Normal app exit also restores audio. An abrupt process kill
on the receiving desktop cannot run restoration.

While another device keeps this one silent, its pill shows a speaker mark that names the device
(`mute_holders.rs`). It appears after 0.3 seconds, so a shortcut that was only tapped shows nothing,
and not at all if the device was silent already. Clicking it ends the mutes of everyone who asks at
that moment, and what was paused goes on. The click stays on the device. The connection and its
heartbeats go on, so the other device sees neither a refusal nor a failure and does not ask again.

A click holds until the dictation ends. Each request carries a random ID for its dictation, used for
nothing else and not stored, so a connection that breaks off and returns is still the same
dictation. Older versions ignore the ID and send none. Theirs count as the same dictation if they
return within 15 seconds and never said that the first one ended.

On Android, the accessibility service applies temporary media volume changes
through the existing bridge. Calls, alarms, and ringtone volume stay unchanged.
The service preserves only the prior media volume it changed and respects
volume changes made while muted. After a service or process restart, it restores
that saved level when media volume is still zero. Keep Verenu and its
accessibility service running; Android can suspend background apps. Bridge
polling adds a short delay to applying and releasing mute.

A silenced device always mutes its output. Unless it is set to only mute, it also pauses what plays:

| System | How | Calls |
| --- | --- | --- |
| Linux | MPRIS players that are playing | A player whose program records from a microphone is left alone. So is every player when PipeWire cannot say who records, or a recorder cannot be told apart, such as one in a sandbox |
| Windows | System media sessions that are playing | Nothing is paused while another program records from a microphone. Windows does not say which program a session belongs to |
| Android | Temporary audio focus, so apps pause and resume by themselves. Android gives it only while the screen is on, so with the screen off the phone only mutes | Focus is not taken during a call or while any app records. The call keeps its sound |
| macOS | Not possible. No public interface controls other apps, and the media key only toggles | Muted |

Verenu resumes only what it paused itself, after the last device that asked is done or gone. On Linux
and Windows it watches each player it paused. One that plays or stops in the meantime was changed by
someone, and is not resumed. A player that pauses again while it is already paused reports nothing,
so Verenu cannot notice that. A dictation on the device itself uses the same media controls with its
own setting and does not look for calls.

The SQLite change log tracks stable row identifiers and last-writer-wins stamps.
Every change is a row in it, deletes included. The log keeps the newest entry of
each row, so any earlier position can be continued and a deleted row stays
deleted.

### The link

Two paired devices exchange single encrypted packets (UDP). There is no
connection to keep open, so an idle pair sends nothing at all. A change leaves
about 20 ms after it is saved. It is one packet, and the other device answers
with one packet of 9 bytes once the change is saved there. `line.rs` turns
messages into packets, `office.rs` starts and restarts the exchange with each
device, `lines.rs` connects both to the network, and `link.rs` decides what to
send:

- **What is sent.** Only changes the other device does not have. Rows that a
  device sent, or that it made itself, are never sent back to it. Settings and
  word counts travel when their value changed. An edit to a Context or a snippet
  travels as the difference from the last version both devices had. If the other
  device no longer has that version, it asks for the whole row.
- **Order.** New changes go first. After a first pairing or a long time apart,
  Contexts, vocabulary, and snippets follow, then history from the newest
  dictation back.
- **Position.** The receiver saves how far it got in the same transaction as the
  data (`ledger.rs`). A connection that breaks at any point continues from there.
  Nothing is lost and nothing arrives twice. A change that refers to a row that
  has not arrived is kept and applied once it does.
- **Slow networks.** Old history only uses part of the way, so a new change
  never queues behind it. The cleanup cache stays home when an answer takes
  longer than 30 ms.
- **Lost packets.** A packet without an answer is sent again after a little more
  than the usual round trip. Packets can arrive twice or in any order; each one
  is used once.
- **Lost signal.** After three attempts, only an 11-byte question goes out: every
  two seconds in the first minute, then less and less often. The pause is a
  twentieth of the time the other device has been away, and an eighth after ten
  minutes, up to 15 minutes. A new change, another
  network, or any sign of life starts an attempt at once, and everything that
  waits follows.
- **Moving.** A device that changes networks keeps going from its new address.
  The other one follows the first valid packet from there.

### Finding the fastest way

One address is enough to start: from pairing nearby, or from Tailscale connection
details. The devices then find the rest themselves (`office.rs`):

- **Telling.** Two seconds after a line starts, and when a device's own addresses change,
  it tells the other device up to 8 of them, over the encrypted line. That is one packet of
  4 bytes for each address and 13 more, and the other device answers it. It includes
  Tailscale's address and leaves out virtual networks and phone networks, where nobody can
  reach a device. The same addresses are not told twice while Verenu runs.
- **Choosing.** The same question goes to every known address at once. The other device
  answers the copy that arrives first, and both go on there, so the fastest way wins. This
  happens once when a line starts, when a new address is learned, when a device changes
  networks, and after two attempts without an answer. Nothing is sent to compare addresses
  while everything works.
- **One-way networks.** If a device can call over an address but cannot be called there,
  the pair moves to another one where both work. Only if there is none does it use a
  connection.
- **Remembering.** The 12 newest addresses of each device are kept for the next start.

Versions that do not know the packet ignore it. They get it three times and are then left
alone, and the pair stays on the addresses it knew before. A pair that only gets through on
a TLS connection does not tell addresses either.

### Finding each other when every address changed

Two devices can both get new addresses while they are apart, for example from a new router.
Then no known address answers. The second attempt in a row without an answer therefore also
goes to a multicast group on the local network, `239.255.86.82` port `38686`, and so do the
third, fifth, ninth, and so on. A device that stays off for a day costs 8 such packets.

The packet is the same call or 11-byte question that a known address would get. Only the
paired device can read it, and it answers directly. Nobody else can tell from it who sent it
or for whom it is: it has no name, no ID, and no Tailscale address, and it leaves from a random
port. A stranger does see that some device at this address uses Verenu. The packet does not
leave the local network.

Versions up to 0.21.0 noted no addresses at all, because every device was visible all the
time. A device that knows no address that works for a paired one, and has no key to call it either, asks the same group for it, with 27
bytes: a random number, its port, and a hash over those and the certificate fingerprints of
both devices. The other device recognizes itself by the hash. Somebody who has connected to
both devices before and kept their certificates could do the same, but learns no more than by
connecting to this address again, since a certificate has the device's ID in it. The device then connects, which still takes
the right certificate. This happens after 0, 5, 15, and 45 seconds and then every 10 minutes,
again from the start after a change of network, and ends once the two have met. If only one of
the two was updated, the older one cannot see it any more, so the newer one makes the contact.

This does not work across networks, on Wi-Fi that keeps its devices apart, or through a
firewall on the receiving device that blocks the group. A firewall on the sending device that
only lets answers in can block the answer. Android only hears the group while Verenu is on the
screen. An older version does not listen to the group, and is found through mDNS as before.

### Starting without a connection

The first packet to a device is a call. It names nobody in readable form, and
only the called device can read it. The answer makes fresh keys, and everything
personal waits for it: a call contains a greeting with positions in the change
log and no names or text. Somebody who steals a device later cannot read what
was sent before.

The handshake is Noise `KK` with X25519, ChaCha20-Poly1305, and SHA-256. Its key
is derived from the device's identity key, so there is no other secret to store.
Paired devices give each other the public half inside the pinned TLS connection,
and SQLite keeps it in `sync_lines`. That row goes away when a device is removed or
gets another certificate. Packets use AES-256-CCM with an 8-byte tag, as the TLS suites
for small devices do. A longer tag would add 8 bytes to every packet. Eight
bytes mean that a guess is right once in 2^64 packets, and a line ends after
2^20 wrong ones.

A call that is repeated or recorded and sent again has no effect: each one
carries a time that has to be newer than that of the last call from that device.
Packets that are not from a paired device get no answer at all.

### When packets cannot be used

A TLS connection remains for the first contact after pairing, for the exchange
of public keys, and for networks that block UDP. A device first calls for up to
three seconds and then connects. If the call is answered later, the pair moves
to packets. If the connection works and packets do not, the pair stays on the
connection and tries packets again after 10 minutes, then after twice as long,
up to a day, or at once on another network. On a connection:

- An idle pair sends a TCP keepalive every 15 minutes.
- While changes wait and nothing answers, Verenu dials again in parallel on
  every known address, and starts a new attempt every 1.5 seconds. The first
  connection that gets through wins. A reconnect resumes the TLS session, and
  the certificate pin is checked every time.
- If both devices dial at the same moment, both keep the connection opened by the
  device with the smaller identifier. Otherwise the newer one replaces the older.

### A sync that is much bigger than normal

When a device has much more to catch up on than usual, **Settings > Sync** shows a bar on the
row of the device it syncs with, on both ends, and one notification says that it has started.
The code is in `catch_up.rs` and `catching_up.rs`.

- **What counts as big.** 3,000 records left to send and get together (`BIG`), counted, not
  guessed from how long a device was away. A dictation is two to four records: its text and
  one for each provider call. So the limit is about 1,000 dictations. On top of that, nothing
  is shown before it has run for two seconds. An ordinary sync, the first one after an update,
  and pairing two devices again that share their history stay far below.
- **Counting.** Only old changes that go out as a backfill count. The sender counts them with
  one query that steps through the log and keeps nothing, after the two have found out what
  they share. It says the number once, in a note of up to five bytes, just before the first page.
  Fewer than 100 records leave without it, so small syncs cost what they did before.
  From then on each device subtracts what was saved, so there are no progress messages.
  A new link sends the number again. If a third device brings part of the same data meanwhile, the
  sender counts again, at most every 5 seconds and only if it has other paired devices, and sends the new number only if it is off by more than 5%.
- **The bar.** It covers a share of what is left with each record, so new work slows it down and
  never moves it back. It shows at most 99% until both devices have everything, and then says so for six seconds.
- **Unknown amounts.** A version without this ignores the number and does not send one. The device with this version then
  shows a bar without a percent once 3,000 records have arrived, and how many there are so far.
  In the other direction it knows what it sends itself.
- **Interruptions.** The state is saved with the pair (`sync_peers.catch_up`), in the same
  transaction as the changes for the device that receives. A new connection, another route, and a restart go on from
  there. While the other device is away, the row says where it stopped. A failure shows its reason
  instead.
- **Several devices.** Each row has its own bar with its own numbers, and nothing adds them up.
- **The notification.** One for each catch-up, noted in the database, so a retry or a restart does not repeat it. A
  second device that catches up at the same time, or within an hour after the first, is covered by the same one. It names the
  other device and never anything from your dictations. Nobody gets it who has Verenu in front of them, and a system
  that does not allow notifications shows none. Verenu does not ask for the permission because of this. A click opens
  **Settings > Sync**, on Linux for up to an hour and as long as the same copy of Verenu runs.
- **Android.** The notification appears if the app is in the background and still running. Android can
  pause or end an app there at any time. The sync then stops, nothing is lost, and it goes on
  from the same place when Verenu runs again, without a second notification.

### Limits

`limits.rs` says how often a device may ask another one for something. Each kind of request
has a budget that fills up again by itself. The receiver counts for itself and does not trust
the sender. The sender uses about half of what the receiver allows, so two normal devices never
meet a limit.

| What | Counted for | At once | Then |
|---|---|---|---|
| Messages with changes | paired device | 600 | 40 a second |
| Old history and receipts | paired device | 4,000 | 400 a second |
| Questions about app icons | paired device | 200 | 2 a second |
| Letters about linking | paired device | 40 | 1 every 5 seconds |
| Comparing histories | paired device | 150 | 1 a second |
| Mutes | paired device | 40, and 4 that overlap | 1 a second |
| Calls | paired device and address | 20 | 1 a second |
| Connections | paired device and address | 60 | 2 a second |
| Unreadable packets | address | 100 | 10 a second |
| Requests to pair | address | 6 | 1 every 20 seconds |
| Wrong pairing codes | this device | 5 | 1 every 5 minutes |

- **Over a limit.** A message that came too early is still saved, and the next one is read
  later. A question is answered later, a mute is asked for again, and a call or connection is
  repeated. Nothing is dropped for good and nothing is unpaired. Verenu shows nothing, because
  there is nothing to do.
- **Holding back.** Changes that wait for the sender's own budget leave together in one message.
- **Room for others.** One unknown address can have 3 open connections, and 2 of the 8 places
  stay free for addresses where a paired device was reached. All unknown addresses together
  start 5 calls a second, which does not count against known ones.
- **Codes.** Each attempt counts before the code is checked, also when the other side breaks
  off, and a correct one is given back. That allows about 290 of a million codes a day, and each
  one still needs somebody at one of the devices. The count starts over with the app.
- **Memory.** The budgets are in memory: at most 256 for devices and 256 for addresses. When a
  table is full, the least used budget goes first, so a flood of addresses does not clear the
  one that did too much. The list of devices nearby ends at 64.

A first sync of 2,000 dictations and a resync of 1,500 use at most 1% of each data limit.

### The format

`wire.rs` writes every change with each field guessed from the ones before it,
and `sync-codec` compresses the result. Both devices train the same model on what
they exchange, starting from the short text in `sync-codec/src/prime.txt`. Before
the first new change on a line, both also train it on the 150 newest dictations
that they share. They compare a checksum first, and skip this when it differs. New
rows are named by time, change number, and device, which the other device already
knows, so an identifier costs nothing. The format has a name, `transport::LINK`,
that the devices compare during the TLS handshake. A test fails when the bytes
change without a new name.

A message holds at most 200 rows, and a page of old history at most 512 KB of JSON
unless one row is larger. These pages, which are most of a first sync, are saved in
groups, because every save rewrites parts of the same indexes.
A group has at most 800 rows and 512 KB of JSON, and is saved atomically
together with the position it reaches. On a connection, the sender ends a group by
asking for an answer. Older versions ask with every page. Without an ask, a group
waits 250 ms for its next page and 700 ms in all. Over packets, only pages that have
arrived already are saved together. Pages that were not saved are
not confirmed, so after a cut they are sent again. The database stays locked while
a group is applied, and a dictation needs the same lock, so per-row work must stay
small.

A connection sends more at once while its network round trip stays short. The time
that the other device takes to unpack and save does not count as a slow network, but
above 3 seconds the sender sends less at once, because something new would wait behind
it. The pair moves on to packets only when all history is saved, or the rest would be
sent twice.

When both devices have everything, or the link ends before that, each logs one line
with the duration, the records, and the bytes in both directions. It never has
names, addresses, or content. Change log compaction runs in the background and removes
entries that a newer one replaces.

A commit hook notices local changes. A check every 750 ms remains as a safety
net. History retention remains device-local. Manual **Sync now** waits until both
devices have saved everything that the other one had when it was pressed, and reports
offline devices or errors. Changes made after that do not count, and neither does the
cleanup cache.

For that, the device asks the other one to say when all of it is on its way, and the answer
comes after the last of those changes, whether they are new ones, history, or settings. If a
row has to be sent again whole, it asks once more. The question and the answer are a few bytes
each, and nobody sends them unless somebody pressed the button. If the link ends first, or
nothing at all comes back for two minutes, **Sync now** fails. A device from before data
version 7 is not asked. With it, **Sync now** waits only for what this device sends and for
history that has started to arrive.

### Names and icons of apps

A dictation names its app by ID and carries nothing else about it. A device that
does not have that app asks the other one for its name and icon (`badges.rs`).

- It asks when a new dictation arrives from an app it does not know, and when a
  page shows such an app. Older history is not asked about before somebody
  looks at it, so a big first sync does not bring a burst of icons.
- Questions and answers do not touch what the compressor has learned, so a dictation
  costs the same number of bytes whether or not there were any.
- Questions and answers only leave while nothing else is waiting or
  unconfirmed, one answer at a time. A dictation never waits for one.
- An answer is at most 1,170 bytes, so it fits into one packet. It holds the
  name, up to 64 colors, and one compressed color number for each of 48 by 48
  pixels. There is no image file in it, so nothing has to parse one. An icon
  that does not fit gets fewer colors.
- The answer is kept in `app-badges/` in the data directory, one small file per
  app and at most 300 of them. The database and the dictations do not change.
- "I do not have it" is kept too. The same device is asked again after 1 day,
  then 2, 4, 8, 16, and 32.
- After 30 days, a page that shows the app asks again and sends the first four
  bytes of the hash of what it has. If the icon is still the same, the answer is
  one byte.
- A device that only heard of an app passes on what it heard. This is how a
  third device learns about it.

Devices with data version 1 are never asked, and nothing else changes for them.

### Word counts

Every device shows the same number of all-time words once it has synced
(`data/db/word_counts.rs`). It is the sum of one counter per device, minus the words of
every dictation that somebody deleted, and never below zero.

- **Counters.** Only the device itself changes its counter. It normally grows, so of two
  values the higher one is newer, whatever order they arrive in and whoever passed them on.
  When a device lowers its own counter, because an earlier version counted a dictation
  with too many words, it also raises the counter's epoch. A value from a later epoch
  wins, even if it is lower. The wrong number is then gone everywhere after the next sync.
- **Deletes.** Deleting a dictation keeps its ID and number of words in `deleted_words`.
  The row is the same on every device, so a dictation deleted on two of them, or a delete
  that arrives twice, late, or before its dictation, counts once. Where the dictation was
  made does not matter. Today's words and Insights lose it as well.
- **Cleanup.** The history setting removes text, not words. A device that cleans up
  creates no delete, so neither its total nor that of the others changes.
- **Backups.** A backup carries counters with their epochs. One from an earlier version has
  none, so it never replaces a number that has one. A backup with a dictation that was
  deleted since brings it back on that device, and its words back in every total. The other
  devices do not get the text back, and their Insights do not count it.
- **Removing a device.** The history that came from it stays, and so do its words.
- **Older versions.** A device from before data version 4 gets the counters in their old
  form and keeps the highest value it has seen. It can show a higher total than the others,
  and a delete does not lower it. It passes on what it cannot read, and what it deletes
  counts on updated devices. Its high number does not replace a value with an epoch. The
  total is right as soon as it is updated.

Dictations deleted before the update stay in the total, because their words are not known.

### News from the internet

Some things only one device has to ask the internet for. It tells the others with the same
shared values as settings (`news:` in `engine.rs`).

- **Updates.** `news:update:beta` and `news:update:stable` hold a time and the newest
  version number, about 50 bytes each (`api/update_answers.rs`). While such an answer is
  less than 6 hours old and names nothing newer than the running version, a device does not
  ask GitHub by itself. The newest answer wins. One that is more than 10 minutes in the
  future, or not a plain version number, is ignored.
- **Only a hint.** There is no address, file, or checksum in it. A device that hears of a
  newer version asks GitHub itself, and downloads and verifies the update itself. It also
  asks GitHub itself once a week, so a wrong answer cannot hide updates for long.
- **Nobody there.** A device that knows nothing recent asks GitHub. After a start, it first
  gives its paired devices 20 seconds to say what they know. **Check for updates** always
  asks GitHub.
- **Contributions.** `news:github` holds the username, when GitHub was asked, the last day,
  and 90 daily counts, less than 400 bytes. A device takes it only for its own username and
  its own day, and then does not ask for an hour. Counts from the public commit search are
  not shared.
- **Private contributions.** A device that is signed in with GitHub has counts with a source
  of their own, `signed_in`. It tells nobody about them, and it does not take public counts
  from others. Its paired devices read the public calendar themselves.
- **GitHub username.** It is a synced setting, and the last change wins. Pairing does not
  count as a change, so a device without a username takes the one of the other. Signing in
  with GitHub sets it to the name of that account. A login, or whether a device has one, is
  never sent. If another username arrives, a device that is signed in removes its login and
  asks GitHub to cancel it (`github_login`).
- **Older versions.** A device from before data version 5 is told nothing, one from before
  version 6 nothing about the username and contributions. They keep asking GitHub
  themselves. They get the latest answer once they are updated. The answer to the offer for
  context groups waits for version 6 in the same way.

### Devices without the link

A device on an older build, or on one with another version of the link format,
uses the previous protocol instead: a session of JSON messages after each edit
and every 30 seconds, with a cursor for each direction, batches of 400 changes
that wait for an answer, and snapshots for new or stale peers. The TLS handshake
chooses, so no extra round trip is needed. A call to a device that changed its
version is not answered, and the pair falls back to TLS. Both protocols keep the
same change log and positions, and a pair can move between them at any time.

### Different Verenu versions

Two devices sync when each can read the data the other writes. Their Verenu
versions do not have to match. Every build states two numbers when it pairs and
at the start of a session: the data version it writes (`DATA_VERSION`) and the
oldest one it can still merge (`OLDEST_DATA_VERSION`), both in
`src-tauri/src/sync/compat.rs`. If they do not fit, the session stops before any
data moves, the pairing stays, and both devices say which one needs the update.

Adding a table or a field does not break older devices:

- A field that a build does not know is kept next to the row and sent back when
  that row changes, so an older device never erases it.
- A change to a table that a build does not know is kept, relayed to other
  devices, and included in snapshots.
- A change that a build cannot read is kept, and the rest of the batch still
  applies. A setting with a value that a build does not accept is skipped.
- On every start, Verenu applies what an earlier build could only keep.

This covers whole rows and their top-level fields. A field inside a nested list,
such as one vocabulary entry of a Context, is not kept. Raise
`OLDEST_DATA_VERSION` when a change removes a field, changes its meaning, or
changes a nested list.

Builds from before this check send no data version and refuse every other app
version. They sync only with exactly the same version, so each device needs one
update to a build that has the check.

## Persistent Tailscale connections

An already paired device can have a saved Tailscale IPv4 address and Verenu
sync port. This route is device-local and survives restarts. It works when mDNS
cannot cross networks, and devices that paired nearby learn it from each other. The existing TLS
certificate pin and pairing trust still authenticate the peer. This uses the
sync listener, not the browser development backend or HTTP.

### Setup

1. Install Tailscale on each device and connect them to the same tailnet.
   Open **Settings > Sync > Connect through Tailscale** in Verenu.
2. Check this device's Tailscale IPv4 address against the Tailscale app. If
   Verenu cannot detect it, paste it into the address field. The sync port is
   shown on this page; no Tailscale Serve or HTTPS configuration is required.
3. Copy **connection details** from device A. On device B, paste them into
   **Other device's connection details** and select **Pair connection**.
4. Enter the short pairing code shown on B into the approval prompt on A.
   This authenticates the devices and saves B's route to A.
   A learns B's address from B by itself. If one of them runs an older version
   that does not tell its addresses, select **Connection** under the other device
   and paste its details there.
5. Wait for **Up to date**, then create a Context on either device and check
   that it appears on the other without selecting Sync now.

Only `100.64.0.0/10` IPv4 addresses with a nonzero port are accepted. Connection
details include a device ID and listener address, never a secret or API key.
They do not grant access without the code exchange. The editor rejects details
for a different paired device. An empty connection restores LAN-only routing.
MagicDNS names and HTTPS URLs are not accepted by this raw TLS transport.

Tailscale Serve can also forward this raw TLS connection. It does not forward UDP. On the receiving
device, configure a private TCP forwarder to `tcp://127.0.0.1:<sync-port>` using
`tailscale serve --bg --tcp=<serve-port> tcp://127.0.0.1:<sync-port>`. Use the
device's Tailscale IPv4 address and the Serve port in its connection details;
the copied details normally contain the sync port, so replace that port with
the Serve port before pairing or saving the route. Use raw `--tcp` forwarding,
not HTTPS or TLS termination, so Verenu can verify its own certificate pin.
Choose an unused Serve port and remove only that forwarder when finished.

Both devices must be running Verenu and connected to Tailscale. Firewalls and
tailnet access rules must allow the shown sync port from the other device, for
TCP and UDP. With TCP alone, sync works but stays on a connection. If only one of
the two devices can be reached from outside, that is enough.
Keep **Settings > Sync** open on both until the code is accepted. A device whose page is closed
refuses to pair through Tailscale too.
If the address changes, the devices tell each other. If both are unreachable at the old
address at once, copy fresh details and update the connection on one of them. Do not expose the browser development backend.

### Three or more devices

Pair each new device with an existing device that will stay online. For example,
pair a phone and two laptops with the same desktop. Contexts, history, shared settings, deletion records, and
per-origin counters relay through paired devices. Relaying data does not pair
or grant direct access to another device automatically.

If that desktop is offline, its peers cannot relay through it. Link
the other devices with each other to keep them connected independently, as the next section
describes. A full mesh has three links for three devices and six links for four. Offline edits sync
when a path of online paired devices becomes available again.

On Android, keep Verenu open while syncing. Nearby discovery holds a Wi-Fi
multicast lock only while the activity is visible. Saved Tailscale connections
use unicast. Android may suspend or kill the process in the background; this
feature does not promise continuous background sync or wake a sleeping app.

Connection errors identify the attempted address and TCP port. A timeout cannot
prove which rule blocked traffic, so Verenu does not claim a confirmed firewall
cause. When addresses fail in different ways, the most telling one is shown.
Every known address is tried, 250 ms apart, starting with the one that worked
last. Once a peer responds, an identity mismatch or transfer failure ends that
attempt; trying its other addresses would delay recovery or hide the failure.

### Linking two devices through one they both know

A laptop and a phone that are both paired with the same PC can become a pair without a code.
**Settings > Sync** on the laptop shows the phone under **Link directly**, known through the PC.
Choose **Link** there, and then on the phone, which asks on any page and also in a
notification while Verenu is in the background. Nothing is linked before both taps. After
that the two are a pair like any other: it works without the PC, and either can remove it.
The two muting settings stay as they are, because they already apply to all paired devices.

**Whom you trust.** The PC vouches for both devices. It tells each one the other's name, ID,
public key fingerprint, and addresses, and the two believe it. A PC that somebody else controls could
name a wrong device. That is accepted, because a paired PC already has everything that syncs.
Before anything else is sent, both devices prove to each other on a direct
connection that they hold the keys they were introduced with. Pair with a code if you do not
want to rely on the device in the middle.

How it works (`introductions.rs`, `introducing.rs`):

- **Letters.** Requests and answers are short messages on the encrypted links that exist already. Each
  one waits on its device until the other has confirmed it, so the three never have to be on at
  the same time. The **Sync** page does not have to be open, and strangers see and get
  nothing new.
- **Seven days.** A request ends seven days after the first tap if the two have not met by
  then. This covers the wait for the second tap, for the PC, and for the first direct
  connection. **Settings > Sync** then says what happened, and you can ask again.
- **No second question.** A device that goes away before its request is confirmed sends it again
  when it is back. The PC remembers the numbers of finished requests, up to 256 and for at most
  seven days, so an old copy never asks anybody again. If somebody answers an earlier request while a new one waits,
  the PC sends the new one again.
- **Once, and only for these two.** A request has a random number, and the PC accepts one answer
  to it, only from the device it asked. An answer with another number, for another device, or
  after the end does nothing. The key of an existing pair is never replaced this way.
- **No chains.** The PC only introduces devices that it has met itself on a direct connection. One it was
  introduced to counts from that first connection on.
- **The PC goes away.** If either device is no longer paired with the PC before both taps, the
  request ends. Keys and addresses are only passed on after both taps.
- **No.** A device that you turned down, whose request you took back, or that you removed is not suggested again.
  It stays in the list under **Add a device**, so you can still start it yourself.
- **Both ask at once.** That counts as both taps.
- **Room.** The PC keeps at most 32 open requests, and 8 from one device. A device hears of at
  most 32 others.

The data never goes through the PC because of a link. If the two cannot reach each other directly,
both say so under **Settings > Sync** and keep trying, up to about a minute and a half apart. Put them on the
same network, or use Tailscale on both. Until then, and as before, changes reach them through
the PC while they are paired with it.

**Not sending everything again.** Both usually have the same history already. Before a first exchange, a
device with at least 200 changes to send asks which ones the other has (`compare.rs`). It sorts its changes by time and
sends a 5-byte checksum of the whole list. If the other device has a different one, the list is split into parts,
until the differences are found. Two equal histories take one question of about 20 bytes, and only what is
missing is sent. This also helps when you pair a device again.

All three devices need a version with this feature. With an older one in the middle, or for an
older device, there is nothing to choose, and pairing with a code works as before.

## Automated regression tests

Run the focused suite with:

```bash
npm run test:sync
```

The suite is also part of ordinary Rust tests and the existing CI Rust gate.
The two-device fixture in `src-tauri/src/sync/device_tests.rs` creates separate
temporary SQLite databases and disposable certificates. It opens actual TCP
connections on loopback using ephemeral ports, runs the production TLS and
SPAKE2 code, records peer trust, and runs the production session engine.
It never opens the user's database or credential store, broadcasts discovery,
records audio, injects text, or calls a provider. Connections and sessions
have test timeouts, and temporary device directories are removed afterward.

The fixture covers correct and incorrect pairing codes, more than one batch,
bidirectional offline edits, persistent cursors after database reopen,
settings, scoped vocabulary and corrections, snippets, websites, history,
API usage, lifetime totals, interrupted snapshots, and repeated sessions
without duplicate rows or log amplification. It compares stored content and
relationships independently of each device's local SQLite IDs.

A three-device case verifies relayed content and stale counter gossip.
Another three-device chain checks bidirectional edits and relayed Context
deletions without transitive pairing trust. A four-device mesh checks concurrent
independent edits, offline edits, database reopen, stale gossip, deletion
preservation, history and counter deduplication, and stable logs on repeat sync.
Lifetime counters merge per origin, by epoch and then by maximum, so an older device's
copy cannot change totals. `word_count_tests.rs` covers repaired counters, deletes on two
devices, late and repeated ones, cleaned up history, and older versions. Settings-save failures and unresolved dependencies fail
the session instead of reporting completion; subsequent sessions retry.
Pairing persistence failures do not confirm trust on the initiating device.

Additional engine tests cover snapshot edits during enumeration, batch
rollback, missing dependencies, app-target removals, stale snapshots,
natural-key conflicts, deletion records, protocol identity checks, and
premature completion messages. The incremental test preserves existing peer
rows rather than re-pairing before each session.

## Measuring sync

`npm run bench:sync` runs the real `SyncManager` of two devices in two Linux
network namespaces joined by a virtual cable, and counts every byte and packet
on that cable, including IP, UDP, TCP, and TLS. Five scenarios use a third device
(`sync-bench-three.mjs`), with a cable between each two. netem shapes the cable, so the PC's
own network is not touched. Data directories are temporary. The dictated text is
a public-domain book, downloaded once to `~/.cache/verenu/sync-bench/`.

| Link | Round trip | Rate | Loss each way |
|---|---|---|---|
| `perfect` | 0.4 ms | unlimited | 0 |
| `rtt` | 1 s | unlimited | 0 |
| `narrow` | 40 ms | 150 kbit/s | 0 |
| `onebar` | 300 ms | 100 kbit/s | 3% |
| `quarter` | 800 ms | 20 kbit/s | 10% |

On `rtt` the time in seconds equals the number of round trips.

| Scenario | What happens |
|---|---|
| `edits` | Renames a Context, then adds a word to it, alternating sides |
| `dictation` | One new dictation, alternating sides |
| `app` | Three dictations from an app that only the first device has, with its name and icon after the first one |
| `idle` | Nothing changes for five minutes, scaled to an hour |
| `few`, `lot` | The signal is gone for 45 seconds while one device adds 3 dictations and 2 words, or 500 and 20 |
| `first` | First pairing with 2,000 dictations |
| `cut` | The same, with the signal gone for 20 seconds in the middle |
| `restart` | One app is killed, misses 3 dictations and 2 words, and starts again |
| `muting` | Every mix of the two muting settings, with each device speaking. Also a new pair, the permission taken back during a dictation, pairing again, and a click that unmutes for the rest of a dictation. Only runs when named. With `--other`, the second device is an older build with one setting |
| `update` | Two devices pair on `--other`, an older build, and update to `--binary` one after the other. Then one key cannot be read for a while, and then it is gone |
| `routes` | Two devices pair over Tailscale with discovery blocked. Then both are at home, one leaves and comes back, and the network at home breaks. With `--other`, an older build, only the arrival counts |
| `nearby` | Two devices on one Wi-Fi, with a recording of what a stranger there sees. The page opens, closes, and crashes, a pairing outlives its page, and then both devices get new addresses at once with mDNS blocked |
| `limits` | A stranger opens connections and sends junk as fast as it can while a pair syncs, and then somebody guesses codes. Each scenario also ends with how much of every limit was used |
| `through` | A laptop and a phone are linked through a PC, with `--history` dictations on all three and only addresses like those of Tailscale. Then each device dictates, the PC is off for a while, and the laptop removes it |
| `introduce` | The same three devices: both tap at once, one says no, the three are never on together, no direct way exists for a while, and the pair with the PC is removed before the second tap |
| `mixed` | The same with `--other`, an older build, on device `--old` 0, 1 (the PC), or 2 |
| `words` | The total on Home of the same three devices: deletes on each one offline and the same one on all three, a crash halfway, history cleaned up on one, and an old backup. With `--other`, all three start on the older build, one repairs its number, and they update one at a time, with device `--old` last |
| `big` | A first sync with `--history` dictations, and what both pages show of it. `--break cut`, `restart` or `route` does that halfway. Without it, the second device is then offline for 2,500 and for 60 dictations, and the two are paired again. With `--other`, one of them is older |
| `bigthree` | A phone comes back and gets the same 1,500 dictations from a laptop and a PC at once |
| `detour` | Sync now without a signal, then UDP is blocked while the pair uses it, then the signal is gone |

`--wall udp` blocks UDP, and `--wall answers` only lets replies in, like most
home routers. Other useful options are `--link onebar,quarter`, `--scenario edits,few`, `--reps 10`,
`--history 2000`, `--retries 41` and `--receipts 2352` for more usage records in
`first` and `cut`, `--out result.json`, and `--log debug`. With `--log`
and `--keep`, each device leaves its log in `data/logs`. It needs Linux with
`unshare`, `tc`, `nft`, `Xvfb`, and, for `nearby`, `tcpdump`, and no root. A run fails if the two devices
do not hold the same data at the end.

## Physical two-device check

Use the same app build on both devices and a private network that permits
local device traffic. Open Settings > Sync, pair using the code,
and wait for both devices to report completion.

1. Create a Context with vocabulary, a correction, a snippet, and a website
   on device A. Confirm both the content and assignments on device B.
2. Edit the Context on B. Confirm the edit on A. Remove a website or app
   target and confirm the removal on the other device.
3. Make a synthetic dictation on each device. Check history and lifetime
   totals, then repeat Sync now and confirm totals do not grow again.
4. Take B offline, edit different items on both devices, restart B, and
   reconnect. Confirm both edits arrive without duplicates.
5. Interrupt a larger transfer, reconnect, and confirm it finishes. Remove
   and re-pair a device with older data to check retained deletions.

The single-machine fixture verifies transport and persistence. Physical
devices still need to verify mDNS across the actual network, firewall rules,
OS credential-store access, app matching across operating systems, sleep
and wake, and the native UI. Settings persistence is represented by a test
host in the fixture. Database reopen is tested; restarting two complete
native application processes is not simulated.

The merge model uses wall-clock timestamps with deterministic tie breaking.
Large clock differences and simultaneous conflicting edits remain areas for
the next reliability pass. Last-writer-wins does not preserve both versions
of a conflicting edit.
