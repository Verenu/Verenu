# Legal consent API

Implementation in progress: `get_install_id`, `get_consent_state`,
`skip_legal`, `accept_legal`, and `delete_my_data` are registered. Skip does
not yet have end-to-end verification for every provider. Deletion recovery is
under development and has not been verified end to end on Android or desktop.
Acceptance and sync are not yet verified end to end.

Network-dependent operations must reject with the string `consent_required`
when current consent is absent. The backend implementation is incomplete;
this is the target contract, not a guarantee that every path is gated.
An authenticated request to delete an existing consent record is permitted
without current consent, including while a deletion is pending. An installation
with a recorded never-accepted state deletes locally without a request. Older
identities without that state send an authenticated deletion request because
their acceptance history is unknown.

Features requiring acceptance include analytics; transcription and cleanup
providers, key validation, and provider model and pricing catalogs; Verenu
health, status, and notices; GitHub and T3 integrations; app updates; model and
runtime downloads; local HTTP model servers; and device sync, discovery,
pairing, and remote muting. Network-enabling settings include `analytics_enabled`,
`sync_enabled`, `sync_muting_enabled`, `verenu_service_checks_enabled`, and
`beta_updates_enabled`, `dual_transcription_enabled`, and `cleanup_enabled`;
network cleanup values in `cleanup_intensity`; non-local models in
`transcription_default_model`, `cleanup_default_model`,
`transcription_fallback_models`, and `cleanup_fallback_models`; non-local `transcription_provider` and
`cleanup_provider` selections, nonempty `github_username`, and nonempty
`custom_providers` are also gated
through `save_setting`, `save_setting_if_unchanged`, and
`save_model_settings_if_unchanged`. `import_data` also rejects backups that
would enable these settings without consent, and `delete_custom_provider`
rejects a change that would select a network provider. Provider selection, downloads, update, sync, GitHub,
T3, and credential-validation commands also need this contract. Their complete
command inventory and backend gates are still being audited.

Known network commands include `save_api_key`, `validate_api_key`, `list_provider_models`,
`get_provider_model_catalog`, `check_provider_status`, `check_provider_status_raw`,
`check_global_message`, `check_verenu_api_health`, `check_connectivity`, `check_domain_exists`,
`download_local_llm_model`, `download_local_llm_runtime`,
`download_local_stt_model`, `check_for_update`, `reinstall_latest_update`,
`nvidia_reuse_install`, `nvidia_reuse_realtime_install`, `install_update`,
`connect_t3`, `pull_t3_skills`, `get_github_commits`,
`get_github_username_suggestion`, `sync_pair_connection`, `sync_start_pairing`,
`sync_respond_to_pairing`, and `sync_now`. Background requests and internal
callers also need gates. This list is not yet verified to be exhaustive.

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

The acceptance command requires the versions shown to the user and rejects
outdated versions with an error string starting `consent_version_conflict`,
including when the acceptance endpoint returns HTTP 409. The backend checks
the endpoint before persisting the new acceptance. After a 409 it fetches the
current versions. If they are newer, the app asks for those. If they are not, an
outdated earlier acceptance is kept but unlocks nothing, and any other
installation moves to `skipped`, with gated features off. If the endpoint cannot be reached,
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
  finish, pauses the features listed above, and emits `verenu:consent-changed`
  so the review screen appears. The stored acceptance is kept.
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
