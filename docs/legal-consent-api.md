# Legal consent API

Implementation in progress: `get_install_id`, `get_consent_state`,
`skip_legal`, `accept_legal`, and `delete_my_data` are registered. Deletion recovery is
under development and has not been verified end to end on Android or desktop.
Acceptance and sync are not yet verified end to end.

## What the terms cover

The Verenu terms cover product analytics and Verenu's own service at
`api.verenu.com` (provider status, health, messages, and the version check).
Only these need current acceptance, and they reject with the string
`consent_required` without it. `verenu_permit` and `require_consent` in
`src-tauri/src/legal_consent.rs` enforce this. Turning on `analytics_enabled` or
`verenu_service_checks_enabled` through `save_setting` needs acceptance too.

Everything else works whether the terms are accepted, skipped, or outdated:
transcription and cleanup with the person's own provider keys, key validation,
model lists and pricing, model and runtime downloads, local model servers, app
updates, device sync, and the GitHub and T3 integrations. Those use
`network_permit` and `require_network`, which refuse only while "Delete my data"
is running or pending. New code that contacts Verenu's service must use
`verenu_permit`.

An authenticated request to delete an existing consent record is permitted
without current consent, including while a deletion is pending. An installation
with a recorded never-accepted state deletes locally without a request. Older
identities without that state send an authenticated deletion request because
their acceptance history is unknown.

The app invokes these Tauri commands with `invoke`. The built-in Terms version
is `2026-11-03` and the Privacy version is `2026-11-03.1`; their public URLs are
`https://verenu.com/legal/terms/2026-11-03` and
`https://verenu.com/legal/privacy/2026-11-03.1`.

```ts
type ConsentState = {
  status: 'unanswered' | 'skipped' | 'accepted' | 'update_required' | 'deletion_pending';
  termsVersion: string;
  privacyVersion: string;
  acceptedAt: number | null; // Unix milliseconds
  syncPending: boolean;
};

invoke<ConsentState>('get_consent_state');
invoke<ConsentState>('accept_legal', { termsVersion: '2026-11-03', privacyVersion: '2026-11-03.1' });
invoke<ConsentState>('skip_legal');
invoke<ConsentState>('delete_my_data');
invoke<string>('get_install_id');
```

`delete_my_data` rejects with `github_login_not_canceled`, before it deletes
anything, if GitHub did not confirm that a login from the GitHub sign-in is
canceled. `{ leaveGithubLogin: true }` deletes everything anyway. While the login
cannot be removed from the password store, it rejects with a message to show.

The acceptance command requires the versions shown to the user and rejects
outdated versions with an error string starting `consent_version_conflict`,
including when the acceptance endpoint returns HTTP 409. The backend checks
the endpoint before persisting the new acceptance. After a 409 it fetches the
current versions. If they are newer, the app asks for those. If they are not, an
outdated earlier acceptance is kept but unlocks nothing, and any other
installation moves to `skipped`. If the endpoint cannot be reached,
acceptance can succeed offline with `syncPending: true`; after a later 409 the acceptance
stays in force, the app repeats the version check, and it asks again only if that finds newer versions.
The other commands take no arguments. Commands reject with an error string when local storage fails.
Deletion may return `deletion_pending` until the server confirms deletion.
The installation secret is never returned to the frontend. A copied ID is a
support handle and does not authorize access or deletion.

Browser dev sessions use an isolated synthetic installation secret stored in
their private session directory. They keep acceptance sync pending instead of
writing synthetic acceptance records to the live service.

## Current versions

`src-tauri/src/legal_versions.rs` decides which versions must be accepted: the
newest of the pair built into the app, the pair the server announced since
launch, and the pair already accepted. `get_consent_state` returns that pair,
and the document links use it.

At launch, if the installed acceptance is current and Verenu service checks are
on, the app requests `GET https://api.verenu.com/v1/legal/versions`:

```json
{ "termsVersion": "2026-11-03", "privacyVersion": "2026-11-03.1" }
```

- Versions are `YYYY-MM-DD` or `YYYY-MM-DD.N`, where N is 1 to 9999 without
  leading zeros. They order by date, then by N.
- The response must be HTTP 200 without a redirect, at most 4 KB, and complete
  within 5 seconds.
- The app adopts the pair only if both versions are valid, neither is older than
  the one in use, neither is more than 90 days ahead, and at least one is newer.
  Any other answer counts as a failed check.
- A failed check changes nothing. The app retries after 1, 2, 4, 8, 16, and 32
  minutes, then hourly, until it gets a valid answer.
- When newer versions are found, the app waits for an active dictation to
  finish, pauses analytics and Verenu service requests, and emits
  `verenu:consent-changed` so the review screen appears. The stored acceptance is kept.
- The announced pair is held in memory. After a restart the app relies on the
  next successful check.

Publish in this order. The app links to
`https://verenu.com/legal/terms/<version>` and
`https://verenu.com/legal/privacy/<version>`, so those pages must be live before
the server announces the versions. `POST /v1/legal/accept` and the versions
endpoint must read the same constants, or people will be asked to accept a pair
the server refuses.

A debug dev session never contacts the live endpoint. Set
`VERENU_DEV_LEGAL_VERSIONS_URL` to an `http://127.0.0.1:` address to test it.
