# Use Verenu dictation in your app

Your app can ask Verenu to record, transcribe and clean up speech, and get the
text back. The user approves your app once, sees when it records, and can remove
its access at any time.

Your app gets the final text of the dictations it starts. It cannot read
history, settings, Contexts, API keys or the clipboard.

| Your app | Use |
| --- | --- |
| Node or Electron, on Linux, Windows or macOS | [The JavaScript client](#javascript) |
| Any other desktop language | [The HTTP API](#http-api) |
| Android | [The dictation activity](#android) |
| Inside a Chromium browser | [Native messaging](#browser-apps) |
| Website | Not possible, [on purpose](#websites) |

Verenu must be installed and running. It uses the models, Contexts, vocabulary
and cleanup settings the user already has.

## JavaScript

The client is one file with no dependencies: copy
[`packages/verenu-client`](../packages/verenu-client) into your project. It needs
Node 20 or later. In Electron, use it from the main process.

```js
import { Verenu } from 'verenu-client';

const verenu = new Verenu({ name: 'My app', tokenFile: '/path/in/your/app/data/verenu-token' });

// First time only: Verenu asks the user. Show the code so they can compare it.
await verenu.connect({ onCode: (code) => showMessage(`Allow My app in Verenu. Code: ${code}`) });

const dictation = await verenu.start();
stopButton.onclick = () => dictation.stop();
cancelButton.onclick = () => dictation.cancel();
const text = await dictation.text;
```

Await `dictation.text` instead of assuming your stop button ends the recording:
the user can also stop or cancel from Verenu. `start()` also accepts `onState`,
`onLevel` (0 to 1, for a level meter) and an abort `signal`. Every failure is a
`VerenuError` with a [`code`](#errors).

Try the [example](../packages/verenu-client/example/dictate.mjs) with Verenu open:

```bash
node packages/verenu-client/example/dictate.mjs
```

## HTTP API

Verenu listens on `127.0.0.1` on a port that changes each time it starts.
Requests and replies are JSON.

### 1. Find Verenu

Read `agent-session.json` from Verenu's data folder:

- Linux: `$XDG_CONFIG_HOME/Verenu`, or `~/.config/Verenu`
- macOS: `~/Library/Application Support/Verenu`
- Windows: `%APPDATA%\Verenu`

```json
{"version":1,"port":49213,"instance":"2f6b…","secret":"9c41…"}
```

The file can stay behind when Verenu closes, and another program may use that
port later. Check that you are talking to Verenu before you send a token:

1. Make a nonce from 32 random bytes, written as 64 lowercase hexadecimal characters.
2. Call `GET /v1/status?nonce=<nonce>`.
3. Compute HMAC-SHA256 with `secret` as the key and the nonce as the message.
   Use both as plain ASCII text; do not decode them from hexadecimal.
4. Continue only if the result, in lowercase hexadecimal, equals `proof` in the reply.

Send every request that carries a token on the same connection as this check, and stop
if that connection closes. A new connection could reach another program.

### 2. Ask for access

Make a token from 32 random bytes, written as 64 hexadecimal characters.

```http
POST /v1/authorize

{"token":"<token>","persistent":true,"proof":"<proof>",
 "client":{"name":"My app","kind":"app","scopes":["dictation"]}}
```

`proof` shows that your app can read `agent-session.json`. It is HMAC-SHA256, in lowercase
hexadecimal, with `secret` as the key and `authorize:<token>` as the message, both as plain
ASCII text. Verenu does not show the request to the user without it.

The reply has a `code`. Show it, so the user can compare it with the request in
Verenu. The request expires after two minutes. Ask for the result about once a
second:

```http
POST /v1/authorization-status

{"token":"<token>"}
```

`status` is `pending`, `approved` or `denied_or_expired`. After approval, store
the token where only this user can read it. Anyone who has it can record through
Verenu. A denied token cannot be used again, so do not ask again until the user
chooses to connect.

With `"persistent":false`, access ends after one hour or when Verenu closes.
`POST /v1/revoke` with `{"token":"<token>"}` gives access up.

### 3. Dictate

Send `Authorization: Bearer <token>` with these requests.

| `POST` | Body | Result |
| --- | --- | --- |
| `/v1/dictation/ready` | `{}` | `ready`, `busy`, and `reason` when not ready. Does not open the microphone. |
| `/v1/dictation/start` | `{}` | `session`, `state`, `max_seconds` |
| `/v1/dictation/status` | `{"session":"…","since":1,"wait_ms":5000}` | See below |
| `/v1/dictation/stop` | `{"session":"…"}` | Ends the recording and starts processing |
| `/v1/dictation/cancel` | `{"session":"…"}` | Throws the recording away |

`status`, `stop` and `cancel` reply with:

```json
{"version":1,"session":"…","seq":3,"state":"done","text":"Hello, world."}
```

`state` goes from `recording` to `processing`, then to `done`, `failed` or
`cancelled`. `seq` goes up when the state changes. Pass the last one as `since`
with `wait_ms` (up to 25000) and the reply waits for the next change. `level` is
the microphone level from 0 to 1 while recording.

**Keep calling `status` while recording.** If Verenu does not hear from your app
for 15 seconds, it assumes the app is gone and cancels. The result stays
available for 60 seconds.

### Errors

A failed request has a status other than 200 and a body such as
`{"error":"Verenu is already recording.","code":"busy"}`. Use `code`, not the
sentence.

| `code` | Meaning |
| --- | --- |
| `unauthorized` | No access, or the user removed it. Connect again if the user wants to. |
| `permission_required` | The token has access to something else, not dictation. |
| `busy` | Verenu is already recording or processing, for the user or for another app. Also returned for three seconds after the user cancels your recording. |
| `not_ready` | See `reason`: `not_configured`, `consent_required` or `mic_unavailable`. The user has to fix it in Verenu. |
| `not_found` | The session does not exist, belongs to another app, or has expired. |
| `rate_limited` | Too many access requests were denied. Wait. |
| `forbidden` | The request came from a web page, had the wrong `Host`, or asked for access without a valid `proof`. |
| `invalid` | The request is malformed. |

A dictation that ended without text has its `code` in the status reply:

| `state` | `code` |
| --- | --- |
| `failed` | `too_short`, `too_quiet`, `no_speech`, `transcription_failed`, `capture_failed`, `internal` |
| `cancelled` | `cancelled_by_app`, `cancelled_by_user`, `client_gone`, `revoked` |

The JavaScript client adds `not_running` and `denied`.

## Android

Android apps start a Verenu screen for a result instead of using HTTP. See
[Dictation for other apps](ANDROID.md#dictation-for-other-apps).

## Browser apps

Verenu refuses every HTTP request a browser sends, so an app that runs inside a
Chromium browser as an extension uses
[native messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging)
instead. Verenu is the native messaging host. You do not ship a program of your own.

The user first adds your app's ID under **Settings > Integrations > Browser apps**.
Show the ID (`chrome.runtime.id`) in your app so they can copy it, and keep it the
same in every build. Adding the ID only lets your app ask. The user still allows it
like any other app.
Removing the ID stops new connections. Removing the app from **Apps that can use dictation** ends access at once.

Ask for the `nativeMessaging` permission and connect to `com.verenu.dictation`:

```js
const port = chrome.runtime.connectNative('com.verenu.dictation');
port.onMessage.addListener(({ id, ok, result, error }) => { /* match by id */ });
port.postMessage({ id: '1', op: 'pair', token, name: 'My app' });
```

Every message has an `id` that you choose and an `op`. The reply has the same `id`,
and either `ok: true` with `result` or `ok: false` with `error.code`, `error.message`
and sometimes `error.reason`. Replies can arrive in a different order.

| `op` | Fields | Same as |
| --- | --- | --- |
| `hello` | none | Replies with `protocol` and `running` |
| `pair` | `token`, `name` | `/v1/authorize`, for lasting access to dictation |
| `pair_status` | `token` | `/v1/authorization-status` |
| `unpair` | `token` | `/v1/revoke` |
| `ready` | `token` | `/v1/dictation/ready` |
| `start` | `token`, optional `site` | `/v1/dictation/start` |
| `status` | `token`, `session`, optional `since`, `wait_ms` | `/v1/dictation/status` |
| `stop`, `cancel` | `token`, `session` | `/v1/dictation/stop`, `/v1/dictation/cancel` |

`site` is the host name the user is dictating into, such as `example.com`. The pill
shows it instead of your app's name when the recording starts. The code is `not_running` when Verenu is closed. If the port closes, Verenu
cancels the recordings your app started through it.

Start a recording only after a real click in your app's own interface, or on a button
you check with `event.isTrusted`. Never let a page's script start one.

This works in Chrome, Chromium, Brave, Edge, Vivaldi and Ardia. Open the browser once
before you add your app's ID, so that Verenu can find its profile folder. Browsers
installed through Flatpak or Snap cannot start Verenu.

## Websites

A website cannot use this API, and there is no setting to allow it. Any page the
user visits could otherwise ask for the microphone without the browser's own
permission prompt.

## What the user sees

- A request that names your app and shows the code, with **Deny** and **Allow**.
- Verenu's recording pill for the whole dictation. It shows your app's name, or the
  `site` a browser app gave, for a moment at the start and again when the user points
  at the pill. The user can stop or cancel there. Your app cannot hide it.
- Your app under **Settings > Integrations**, with when it last used dictation and
  a button to remove it. Removing it stops a recording that is running.

Dictations your app starts appear in the user's history like any other. The name
is what your app says it is, so the user should compare the code before allowing
it. Programs that already run as the same user on the computer can read that
user's files; this permission does not protect against them.
