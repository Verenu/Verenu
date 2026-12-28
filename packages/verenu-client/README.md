# verenu-client

Use [Verenu](https://verenu.com) dictation from a Node or Electron app. No
dependencies. Verenu must be installed and running.

```js
import { Verenu } from 'verenu-client';

const verenu = new Verenu({ name: 'My app', tokenFile: '/path/in/your/app/data/verenu-token' });
await verenu.connect({ onCode: (code) => console.log(`Allow My app in Verenu. Code: ${code}`) });

const dictation = await verenu.start();
setTimeout(() => dictation.stop(), 5000);
console.log(await dictation.text);
```

| Method | |
| --- | --- |
| `isRunning()` | Verenu is open. |
| `isConnected()` | The user approved this app. |
| `connect({ onCode, signal })` | Asks the user. Does nothing if already approved. |
| `ready()` | `{ ready, busy, reason }`, without opening the microphone. |
| `start({ onState, onLevel, signal })` | Records. Returns `{ text, stop(), cancel() }`. |
| `disconnect()` | Gives up access and deletes the token. |

Errors are `VerenuError` with a `code`. The codes, the HTTP API for other
languages, and what the user sees are in
[Use Verenu dictation in your app](../../docs/DICTATION_API.md).

Example: `node example/dictate.mjs`. Tests: `npm test`.
