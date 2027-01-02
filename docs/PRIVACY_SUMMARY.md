# Privacy & Data

Verenu doesn't run an account system. Configured desktop and Android builds
include optional pseudonymous product analytics, which turns on when you accept
the terms. Disable it during onboarding or in Settings -> Privacy. Dictated content and private
account or device identifiers are excluded; random analytics identifiers are
sent. See the [analytics contract](ANALYTICS.md) for the exact event and identity
rules.

## What stays on your device

- Your API keys in Windows Credential Manager, macOS Keychain, Linux Secret
  Service, or Android Keystore-backed encrypted preferences
- Your GitHub login, if you sign in to count private contributions, in the same secret store. The private counts stay on this device too
- Your settings, provider preferences, context groups, targets, and tone preferences
- Your transcription history
- Your context vocabulary, snippets, and Auto-learn data
- Local logs, unless you explicitly export them

## What leaves your device

- **Recorded audio** goes to the transcription provider you chose when you finish a dictation unless transcription is local
- **Raw transcription text** goes to your chosen cleanup provider if cleanup is enabled
- **Cleanup context** goes along with cleanup requests, including context instructions, cleanup settings, and model metadata
- **Context website checks** send the domain you typed (nothing else) to DNS when you attach a website to a context group, to confirm it actually exists before saving it
- **Terms acceptance** sends a random install ID, the accepted versions, and the time to `api.verenu.com`
- **Update checks** request GitHub release metadata without sending dictated text, history, or keys
- **GitHub contributions** send your GitHub username and a date range to GitHub if you enter one. If you sign in, the login goes to GitHub and nowhere else
- **Verenu service checks** optionally request public provider status, health data, and the current terms and privacy versions from `api.verenu.com`; disable them in Settings → Privacy
- **Feedback** opens a PostHog form in your browser, with your app version and operating system in the link. Your answers are sent only when you submit the form. Verenu never adds dictated text, keys, file paths, or logs

## Optional product analytics

Configured builds send approved usage events, safe settings summaries, and
sanitized failure categories. A crash report names the Verenu source file and
line that failed, never a path from your device. Analytics uses a persisted random installation
ID, session IDs, and per-dictation run IDs. The installation ID allows
cross-launch usage measurement and is deleted from your device, with any unsent
events, when analytics is disabled. Events already sent are not deleted.
Re-enabling creates a new ID. These IDs are not derived from accounts,
hardware, pairing identity, or user content. See [Data and privacy](DATA_AND_PRIVACY.md)
and the [analytics contract](ANALYTICS.md) for exclusions and opt-out behavior.

## One important caveat

Once your audio or text reaches a third-party AI provider like Groq, OpenAI, Google, or AssemblyAI, that provider's own retention and privacy policies apply. Verenu has no control over what happens on their end.

For on-device dictation processing, use local transcription with local cleanup
or Cleanup Off. Local transcription with cloud cleanup still sends transcript
text to the cleanup provider. Model downloads, update checks, and optional
analytics are separate network activity.

## Want the full breakdown?

This page covers the essentials. For the full technical breakdown, including a feature-by-feature data map, backup and export contents, and key storage details, see [DATA_AND_PRIVACY.md](DATA_AND_PRIVACY.md).

## Related Docs

<p align="center">
  <a href="DATA_AND_PRIVACY.md"><img alt="Full Privacy Doc" src="https://img.shields.io/badge/Full-Privacy%20Doc-c44632"></a>
  <a href="API_KEYS.md"><img alt="API Keys" src="https://img.shields.io/badge/API-Keys-5b554a"></a>
  <a href="SECURITY.md"><img alt="Security Policy" src="https://img.shields.io/badge/Security-Policy-2b2422"></a>
</p>
