# Product analytics contract

Verenu sends pseudonymous product analytics from configured builds on Windows,
macOS, Linux, and Android. Analytics turns on when the user accepts the terms,
unless they turned it off themselves. It can be turned off during onboarding or
in Settings > Privacy.

This is schema version 5. All events go through `src-tauri/src/analytics.rs`,
which owns the allowlists, consent state, identity, and delivery. The Android
service reports to that code through the local bridge and never contacts PostHog.
`scripts/check-analytics-contract.mjs` compares this page with the code and runs
in `npm run test:ci`.

## Consent states

| State | When | Effect |
| --- | --- | --- |
| Enabled | The current terms are accepted and `analytics_enabled` is not `false` | Events are recorded and sent |
| Paused | The terms are unanswered, or a newer version needs an answer | Nothing is recorded or sent. The local ID, milestones, and unsent events stay for later |
| Opted out | The user turned analytics off, skipped the terms, or asked for deletion | Nothing is recorded or sent. The local ID, milestones, and unsent events are deleted |

The choice is applied as soon as it is saved. Accepting the terms reports the
current launch, so the first session is complete. A dictation that began before
a state change is not reported.

Opting out does not delete events that PostHog already has. They stay under the
old random ID. Turning analytics on again creates a new ID.

## Identity

| Identifier | Lifetime |
| --- | --- |
| Installation ID (`distinct_id`) | Random. Kept in the app-data folder until opt-out or data deletion |
| `analytics_session_id` | One app launch |
| `$session_id` | PostHog's own session. Changes after 30 idle minutes or 24 hours |
| `run_id` | One dictation |

No identifier comes from an account, device, pairing, network, or user content.
Metrics count installations, not people. One device can count twice if the user
opts out and back in.

## Events

| Event | Sent when |
| --- | --- |
| `app_launched` | Once per launch, or at the moment analytics becomes allowed. `first_launch` is true only for a new installation ID during setup |
| `setup_started` | Setup is open |
| `setup_step_viewed` | A setup step is shown |
| `setup_step_completed` | The user moves forward from a step. `step_result` says if they completed it, skipped it, or jumped past it |
| `setup_step_duration` | The user leaves a step |
| `setup_provider_selected` | The user leaves the provider step |
| `api_key_checked` | An API key is saved or checked |
| `setup_blocked` | Something stops the user in setup. `block_reason` says what. Each reason is sent once per step and launch |
| `setup_closed` | The window or app is closed before setup is saved. `setup_step` is the step on screen. Sent once per step and launch |
| `setup_completed` | Setup is saved |
| `model_download_started` | A speech model, cleanup model, or cleanup engine starts downloading |
| `model_download_finished`, `model_download_failed`, `model_download_cancelled` | That download ends. `download_failure` gives the cause of a failure |
| `first_dictation` | The first dictation after setup ends, or cannot start. Sent once per installation |
| `settings_snapshot` | At launch and when setup completes. Values are the ones the app uses, including defaults |
| `setting_changed` | A tracked setting takes a new effective value after setup |
| `dictation_started` | Recording starts |
| `recording_finished` | Recording stops |
| `dictation_cancelled` | The user cancels |
| `pipeline_stage_started`, `pipeline_stage_completed` | A pipeline stage starts or ends. Duration is left out when the stage was skipped or served from cache |
| `pipeline_failed` | A run fails. Discarded recordings never send this |
| `retry_attempted` | A retry starts. The first retry is attempt 2 |
| `fallback_used` | A backup replaces a provider or insertion method. Names the provider that failed and why |
| `context_match` | The context for a dictation is resolved |
| `insertion_attempted` | Text is ready to insert |
| `dictation_inserted` | Text was inserted or copied |
| `dictation_outcome` | The one final result of a run |
| `usage_milestone_reached` | The installation reaches 5, 10, 25, 50, 100, 250, or 1,000 dictations |
| `feature_used` | First use of a feature per launch. This measures adoption, not how often a feature is used |
| `input_health` | The microphone or voice detection reports a state. Healthy states are sent once per launch |
| `permission_event` | A system permission is requested or checked |
| `sync_flow` | Pairing starts, completes, or fails |
| `sync_started`, `sync_completed`, `sync_failed` | A sync runs. Each automatic result is sent once per launch |
| `update_available`, `install_requested`, `install_failed` | An update is found, started, or fails |
| `first_launch_after_update` | The first launch on a different version |
| `$exception` | An application error. See [Error Tracking](#error-tracking) |

`dictation_outcome` is the denominator for reliability. Every started run gets
one. A run that is still open when the app quits normally ends as `interrupted`.
A crash or a forced stop can still leave a run without an outcome. On Android,
the run stays open until the accessibility service says what it did with the text.

A recording that is too short, too quiet, silent, rejected by voice detection, or
transcribed as nothing is discarded, not failed. It always ends as
`rejected_expected` with the cause in `reason`, however the recording was stopped.
A refused password field on Android ends the same way.

`success_cleanup_unavailable` means cleanup was on but gave nothing usable, so
the raw transcript was inserted. Before schema 5 those runs counted as
`success_clean`. `total_duration_ms` includes speaking time;
`processing_duration_ms` starts when recording stops.

`first_dictation` answers whether Verenu worked the first time it was used for
real. Dictations made during setup are practice and never count. A cancelled or
interrupted dictation is passed over, and the next one is reported instead. A
dictation that another app started does not count here or towards milestones. If
the microphone or a permission stops the recording, the event has no `run_id`.
Only installations whose first launch was reported are tracked, so an update
does not turn an existing installation into a new one. Progress is kept in
`analytics_first_dictation` in the app-data folder and deleted on opt-out.

`setup_blocked` is sent when a cause has lasted a second on screen. A missing
permission must last 30 seconds, because everyone arrives at that step without
permissions. A missing key counts once the user tries to continue without one, or
reaches the test step. Someone who fixes the cause can still finish setup, so
compare it with `setup_completed` and `setup_closed`.

A download that is still running when the app quits, or when analytics is
switched on or off, has no end event. If
the app is killed, or swiped away on Android, `setup_closed` is not sent. The step
on screen is held in memory only. There is no event for turning analytics off.

`not_configured` means no transcription provider has a key. `model_not_downloaded`
means the chosen local model has no files on the device.

## Properties

Unknown values become `unknown` or `other`. Counts and durations are clamped.
Custom provider names and model IDs are never sent; they become `custom` and
`custom_model`.

<!-- generated:properties -->
| Event | Properties |
| --- | --- |
| `app_launched` | `first_launch` |
| `setup_started` | none |
| `setup_completed` | none |
| `setup_step_viewed` | `setup_step` |
| `setup_step_completed` | `setup_step`, `step_result` |
| `setup_provider_selected` | `provider` |
| `api_key_checked` | `provider`, `key_result`, `during_setup` |
| `setup_step_duration` | `setup_step`, `duration_bucket` |
| `setup_blocked` | `setup_step`, `block_reason` |
| `setup_closed` | `setup_step`, `close_kind` |
| `model_download_started` | `download_kind`, `during_setup` |
| `model_download_finished` | `download_kind`, `during_setup` |
| `model_download_cancelled` | `download_kind`, `during_setup` |
| `model_download_failed` | `download_kind`, `during_setup`, `download_failure` |
| `first_dictation` | `run_id`, `status`, `reason`, `failure_stage`, `transcription_provider` |
| `settings_snapshot` | `snapshot_reason`, `cleanup_enabled`, `voice_commands_enabled`, `dual_transcription_enabled`, `noise_reduction`, `auto_learn_enabled`, `contextual_formatting`, `pause_media`, `transcription_provider`, `cleanup_provider`, `cleanup_intensity`, `history_retention`, `local_model_memory_policy`, `context_group_count`, `feature_breadth`, `mic_mute_button_dictation` |
| `setting_changed` | `setting`, `value` |
| `dictation_started` | `run_id`, `handsfree`, `noise_reduction` |
| `recording_finished` | `run_id`, `recording_duration_bucket` |
| `dictation_cancelled` | `run_id`, `resumable` |
| `feature_used` | `run_id`, `feature` |
| `retry_attempted` | `run_id`, `attempt_bucket`, `retry_reason` |
| `fallback_used` | `run_id`, `fallback`, `failed_provider`, `failed_model`, `fallback_reason` |
| `permission_event` | `permission_type`, `permission_status` |
| `input_health` | `input_outcome` |
| `sync_flow` | `sync_status`, `sync_trigger` |
| `sync_started` | `sync_status`, `sync_trigger` |
| `sync_completed` | `sync_status`, `sync_trigger` |
| `sync_failed` | `sync_status`, `sync_trigger` |
| `update_available` | `from_version`, `to_version` |
| `install_requested` | `from_version`, `to_version` |
| `install_failed` | `from_version`, `to_version` |
| `first_launch_after_update` | `from_version`, `to_version` |
| `pipeline_stage_started` | `run_id`, `pipeline_stage` |
| `pipeline_stage_completed` | `run_id`, `pipeline_stage`, `stage_result`, `duration_bucket`, `duration_ms`, `provider`, `model`, `secondary_provider`, `secondary_model` |
| `pipeline_failed` | `run_id`, `stage`, `category`, `provider`, `model` |
| `context_match` | `run_id`, `match_result`, `match_source` |
| `insertion_attempted` | `run_id` |
| `dictation_outcome` | `run_id`, `outcome`, `status`, `reason`, `failure_stage`, `handsfree`, `total_duration_ms`, `processing_duration_ms`, `recording_duration_ms`, `recording_duration_bucket`, `word_count`, `transcription_provider`, `transcription_model`, `secondary_transcription_provider`, `secondary_transcription_model`, `cleanup_provider`, `cleanup_model`, `context_result`, `retry_attempt_bucket`, `transcription_fallback_used`, `cleanup_fallback_used`, `clipboard_fallback_used`, `cleanup_unavailable`, `recovered` |
| `dictation_inserted` | `run_id`, `delivery_method`, `word_count` |
| `usage_milestone_reached` | `milestone` |
<!-- /generated:properties -->

Every event also carries `analytics_schema_version`, `identity_schema_version`,
`platform`, `os_version` (major version only), `arch`, `app_version`,
`first_seen_version`, `build_channel` (`debug` or `release`), and
`release_channel` (`dev`, `nightly`, `beta`, or `stable`).

<!-- generated:values -->
| Property | Values |
| --- | --- |
| `provider`, `failed_provider`, `secondary_provider`, `transcription_provider`, `secondary_transcription_provider`, `cleanup_provider` | `custom`, `groq`, `openai`, `google`, `assemblyai`, `openrouter`, `xai`, `local`, `apple-intelligence`, `unknown` |
| `model`, `failed_model`, `secondary_model`, `transcription_model`, `secondary_transcription_model`, `cleanup_model` | `apple_system`, `local_catalog`, `custom_model`, `transcription_whisper`, `openai_transcribe`, `openai_gpt_oss`, `chat_model`, `google_gemini`, `google_gemma`, `anthropic_claude`, `groq_qwen`, `qwen`, `meta_llama`, `mistral`, `deepseek`, `moonshot_kimi`, `xai_grok`, `assemblyai_universal`, `other`, `unknown` |
| `setup_step` | `intro`, `analytics`, `provider`, `api_key`, `permissions`, `models`, `writing_style`, `language`, `audio_environment`, `audio`, `try_it`, `complete`, `done`, `unknown` |
| `step_result` | `completed`, `skipped`, `jumped`, `unknown` |
| `key_result` | `valid`, `invalid`, `unverified`, `saved`, `storage_failed`, `unknown` |
| `block_reason` | `no_key`, `invalid_key`, `key_not_saved`, `model_not_selected`, `model_not_downloaded`, `model_downloading`, `model_download_failed`, `language_not_supported`, `microphone_permission`, `accessibility_permission`, `no_microphone`, `microphone_failed`, `shortcut_unavailable`, `settings_not_saved`, `unknown` |
| `close_kind` | `window_closed`, `app_quit`, `unknown` |
| `download_kind` | `speech_model`, `cleanup_model`, `cleanup_engine`, `unknown` |
| `download_failure` | `network`, `timeout`, `source_unavailable`, `disk_full`, `integrity_failed`, `downloads_off`, `storage_failed`, `internal`, `unknown` |
| `snapshot_reason` | `app_launched`, `setup_completed`, `unknown` |
| `cleanup_intensity`, `history_retention`, `local_model_memory_policy` | `none`, `rules`, `light`, `medium`, `high`, `7_days`, `30_days`, `90_days`, `forever`, `keep_loaded`, `unload_after_5m`, `unload_after_15m`, `unload_immediately`, `unknown` |
| `setting` | `cleanup_enabled`, `voice_commands_enabled`, `dual_transcription_enabled`, `noise_reduction`, `auto_learn_enabled`, `contextual_formatting`, `pause_media`, `transcription_provider`, `cleanup_provider`, `cleanup_intensity`, `history_retention`, `local_model_memory_policy`, `mic_mute_button_dictation`, `unknown` |
| `feature` | `dual_transcription`, `cleanup`, `transcription_fallback`, `cleanup_fallback`, `local_transcription`, `local_cleanup`, `noise_reduction`, `contextual_formatting`, `auto_learn`, `media_pause`, `hands_free`, `context_match`, `retry`, `clipboard_fallback`, `unknown` |
| `attempt_bucket`, `retry_attempt_bucket` | `0`, `1`, `2`, `3`, `4+`, `unknown` |
| `retry_reason` | `provider_failure`, `timeout`, `network`, `empty_response`, `output_rejected`, `user_requested`, `unknown` |
| `fallback` | `transcription`, `cleanup`, `clipboard`, `unknown` |
| `permission_type` | `microphone`, `accessibility`, `notifications`, `battery`, `unknown` |
| `permission_status` | `missing`, `request_shown`, `granted`, `denied`, `settings_opened`, `recovered`, `still_missing`, `abandoned`, `unknown` |
| `input_outcome` | `no_input_device`, `microphone_permission_missing`, `capture_initialized`, `capture_initialization_failed`, `zero_audio_detected`, `too_quiet`, `too_short`, `vad_passed`, `vad_rejected`, `vad_internal_failure`, `capture_stream_failed`, `unknown` |
| `sync_status` | `started`, `completed`, `failed`, `pairing_started`, `pairing_completed`, `pairing_failed`, `unknown` |
| `sync_trigger` | `manual`, `automatic`, `unknown` |
| `pipeline_stage`, `stage`, `failure_stage` | `permission`, `capture`, `vad`, `preprocessing`, `transcription`, `dual_transcription`, `cleanup`, `formatting`, `insertion`, `clipboard`, `local_model`, `sync`, `unknown` |
| `stage_result` | `completed`, `skipped`, `cached`, `failed`, `unknown` |
| `category`, `fallback_reason` | `permission_missing`, `permission_denied`, `network`, `timeout`, `provider_unavailable`, `empty_response`, `audio_empty`, `audio_too_short`, `audio_too_quiet`, `vad_rejected`, `model_unavailable`, `local_model_failure`, `insertion_unavailable`, `insertion_failed`, `auth_failed`, `rate_limited`, `request_rejected`, `not_configured`, `model_not_downloaded`, `audio_too_long`, `no_input_device`, `capture_failed`, `interrupted`, `output_rejected`, `storage_failed`, `cancelled`, `internal`, `unknown` |
| `outcome` | `success_clean`, `success_after_retry`, `success_after_transcription_fallback`, `success_after_cleanup_fallback`, `success_after_clipboard_fallback`, `success_cleanup_unavailable`, `rejected_expected`, `cancelled_user`, `failure_terminal`, `interrupted`, `unknown` |
| `status` | `success`, `rejected`, `cancelled`, `failure`, `interrupted`, `unknown` |
| `reason` | `clean`, `retry_recovered`, `transcription_fallback_recovered`, `cleanup_fallback_recovered`, `clipboard_fallback_recovered`, `user_cancelled`, `permission_missing`, `permission_denied`, `network`, `timeout`, `provider_unavailable`, `empty_response`, `audio_empty`, `audio_too_short`, `audio_too_quiet`, `vad_rejected`, `model_unavailable`, `local_model_failure`, `insertion_unavailable`, `insertion_failed`, `auth_failed`, `rate_limited`, `request_rejected`, `not_configured`, `model_not_downloaded`, `audio_too_long`, `no_input_device`, `capture_failed`, `interrupted`, `output_rejected`, `storage_failed`, `cancelled`, `internal`, `unknown` |
| `context_result` | `matched`, `no_match`, `manual`, `unknown` |
| `match_result` | `matched`, `no_match`, `unknown` |
| `match_source` | `automatic`, `manual`, `unknown` |
| `delivery_method` | `direct_insertion`, `clipboard_fallback`, `event_only`, `unknown` |
| `milestone` | `dictations_5`, `dictations_10`, `dictations_25`, `dictations_50`, `dictations_100`, `dictations_250`, `dictations_1000`, `unknown` |
| `duration_bucket`, `recording_duration_bucket` | `<1s`, `1-5s`, `5-15s`, `15-60s`, `60s+`, `unknown` |
| `error_code` | `frontend_unhandled`, `frontend_handled`, `backend_panic`, `transcription_failed`, `cleanup_failed`, `insertion_failed`, `sync_transport_failed`, `update_check_failed`, `local_model_failed`, `capture_failed`, `database_operation_failed`, `update_install_failed`, `unknown_error` |
| `error_category` | `permission_missing`, `permission_denied`, `network`, `timeout`, `provider_unavailable`, `empty_response`, `audio_empty`, `audio_too_short`, `audio_too_quiet`, `vad_rejected`, `model_unavailable`, `local_model_failure`, `insertion_unavailable`, `insertion_failed`, `auth_failed`, `rate_limited`, `request_rejected`, `not_configured`, `model_not_downloaded`, `audio_too_long`, `no_input_device`, `capture_failed`, `interrupted`, `output_rejected`, `storage_failed`, `cancelled`, `internal`, `unknown`, `blocked`, `local_network`, `not_recognized`, `key_changed`, `key_unreadable`, `key_missing`, `update_here`, `update_there`, `update_both`, `storage_full`, `other`, `Error`, `TypeError`, `RangeError`, `ReferenceError`, `SyntaxError`, `URIError`, `EvalError`, `AggregateError`, `DOMException`, `string` |
| `error_callsite` | `frontend_window`, `frontend_boundary`, `panic_hook`, `pipeline_transcription`, `pipeline_cleanup`, `pipeline_insertion`, `pipeline_capture`, `pipeline_finalize`, `sync_command`, `sync_session`, `sync_start`, `updater`, `local_model`, `database_open`, `unknown_callsite` |
| `recovery_method` | `retry`, `fallback`, `clipboard`, `none`, `unknown` |
<!-- /generated:values -->

`value` in `setting_changed` is a flag, a provider, or one of the setting
categories above.

## Error Tracking

`$exception` is built from fixed codes. It never carries an error message, stack
trace, URL, or user text. The interface sends only the class of a JavaScript
error, such as `TypeError`.

A crash also says where it happened: `error_file` is a source file in this
repository, such as `src-tauri/src/lib.rs`, and `error_line` is a line in it.
Nothing else about the place is sent. Code outside the repository, such as a
library, is recorded with an absolute path that can hold a user name, so it is
reported as `outside_repo` with line 0. `unknown` means there was no location.

For Rust panics, the location comes from the compiler. Built interface code is
minified, so each release ships `crash-map.json`, a table of source files and
lines without source text. After a crash, the interface passes positions in the
built files to the Rust code, which looks up the file and line in that table.
`src-tauri/src/analytics/crash_location.rs` checks every file name again before
it is sent, and `crash_tests.rs` compares whole payloads, so a new field or value
fails the tests.

Crashes in different places are separate issues in Error Tracking. A crash that
moves to another line in a later version is a new issue. Read the line against
the source of the `app_version` that sent it.

Fields are `$exception_fingerprint`, `$issue_name`, `$issue_description`,
`$exception_level`, `$exception_list`, `error_domain`, `error_code`,
`error_category`, `error_stage`, `error_severity`, `handled`, `recovered`,
`recovery_method`, `run_id`, `error_callsite`, and, for crashes only,
`error_file` and `error_line`. The single stack frame repeats the callsite, file,
and line. It is not a real trace.

For `sync_transport_failed`, `error_category` is the fixed reason from
`src-tauri/src/sync/failure.rs`, such as `key_changed` or `local_network`. It
carries no address, device name, or error text. A device that is off, asleep, or
has Verenu closed is not a failure, so neither this nor `sync_failed` is sent.

Unexpected dictation, sync, update, local model, database, and interface failures
are reported. Silence, cancellation, and refused password fields are not errors.
`warning` covers causes outside the app, such as a lost network, an invalid key,
or a rate limit. `error` is a handled failure, and `fatal` is a crash. Each
distinct error is sent once per launch, so counts measure affected launches.

## Delivery

Events of about a minute travel together in one gzipped request to PostHog's
[batch address](https://posthog.com/docs/api/capture-v1), so a dictation costs
about 7 KB on the network, not 25 KB, and most of that opens the connection. It
also does not hold up its own upload on a weak signal. Each event
keeps its own timestamp and UUID, so a late event lands at the right time and a
repeated one is dropped by PostHog. Unsent events wait in
`analytics_queue.jsonl` in the app-data folder, up to 1,000, and are retried
after 5 seconds to 5 minutes and at the next launch. On a normal quit
the app waits up to two seconds for them. The project token is not written to
that file. Consent is checked again for every request.

## Ingestion budget

These controls reduce ingestion; they do not impose an organization-wide free
tier limit. PostHog charges for monthly ingestion, so deleting historical events
or shortening retention does not undo that usage. Configure a $0 billing limit
for each enabled product in the organization's billing settings to stop paid
ingestion when its free allocation is exhausted. Excess data is discarded.
See [billing limits](https://posthog.com/docs/billing/limits-alerts) and
[Error Tracking pricing](https://posthog.com/docs/error-tracking/pricing).

The deterministic Rust test `telemetry_volume_workload` prints product-event,
exception, and serialized-payload byte counts for 100 synthetic dictations plus
100 repeated handled errors. Run it with
`cargo test --manifest-path src-tauri/Cargo.toml telemetry_volume_workload --lib -- --nocapture`.
It exercises the production analytics boundary without contacting PostHog.
It measures ingestion volume, not latency, actual billed usage, or compressed
network traffic. Full dictation outcomes and deliveries are asserted separately.

The Rust test `telemetry_volume_workload` prints event and byte counts for 100
synthetic dictations without contacting PostHog.

## Privacy controls

No event contains audio, transcripts, cleaned text, prompts, snippets,
vocabulary, clipboard contents, app or window names, URLs, local paths,
microphone names, API keys, or error text. The only paths sent are Verenu source files in crash
reports.

Every event includes `$ip: "0.0.0.0"`, `$geoip_disable: true`, and
`$process_person_profile: false`. The PostHog project also discards client IP
data and has GeoIP turned off. The HTTPS request still comes from the user's
network address. Events from before those project settings may hold older GeoIP
fields.

## Reading data across schema versions

Filter dashboards to `analytics_schema_version` 4 or later and to
`build_channel = release`. Use `release_channel` to separate nightly, beta, and
stable builds; older events have no value for it. Schema 5 changed these fields:

- `retry_attempt_bucket` was `4+` for runs with no retry. It is now `0`.
- `settings_snapshot` sent saved values only, so an unset default looked off.
- `setup_step_completed` did not separate skipped steps.
- Provider errors were always `provider_unavailable`, and early exits `internal`.
- Discarded recordings also sent `pipeline_failed`, or were counted as
  cancellations when a quick tap ended them. For schema 4, exclude
  `pipeline_failed` events whose `category` is `audio_too_short`,
  `audio_too_quiet`, `audio_empty`, `vad_rejected`, or `empty_response`.
- Android sent its own event shapes through a separate SDK with a separate ID.

## Release Error Tracking preparation

Controlled `$exception` events remain sanitized before transmission; production
symbol files must never be uploaded from the app. Release tooling may build the
frontend with `VERENU_POSTHOG_SOURCE_MAPS=true`, which keeps hidden source maps
without public `sourceMappingURL` comments. Other builds delete them once
`crash-map.json` is made. A CI-only PostHog Error Tracking
upload step still needs to be wired to the release pipeline with a secret that
never ships in the installer. The current Rust release profile uses symbol
stripping, so native symbolication is not available until that release job
produces and uploads matching unstripped Windows PDB/macOS dSYM artifacts.
The public project ingestion token remains the only PostHog credential allowed
inside a shipped build.
