# Add your API key

Verenu does not require an account or subscription. Cloud providers use API keys that you provide. Local transcription and local cleanup do not require an API key.

## Choosing a provider

| Provider | Transcription | Cleanup | Notes |
| --- | --- | --- | --- |
| **Local** | `parakeet-v3` | `qwen2.5-3b-instruct` | No API key. Models are downloaded from Settings -> Models. |
| **Groq** (recommended) | `whisper-large-v3-turbo` | `qwen/qwen3.8-27b` | Free tier with generous limits and fast inference |
| **OpenAI** | `gpt-transcribe` | `gpt-6-luna` | Cloud transcription and cleanup |
| **Gemini (Google)** | `gemini-3.5-transcribe` | `gemini-3.5-flash-lite` | Dedicated transcription plus cloud cleanup |
| **AssemblyAI** | `universal-3-6-pro` | Not available | Transcription only. Offered in setup under the first three. |
| **OpenRouter** | `openai/whisper-large-v3` | `openai/gpt-6-luna` | Offered in setup under the first three. |
| **xAI** | `grok-voice-transcribe-2.0` | `grok-4.3` | Offered in setup under the first three. |

These are the defaults on `master`. In 0.21.0 beta, the cleanup defaults are `gpt-4o-mini` for OpenAI, `openai/gpt-4o-mini` for OpenRouter, and `grok-4-fast-non-reasoning` for xAI. The OpenAI transcription default is `gpt-4o-transcribe`.

Setup offers all six and the on-device option. Groq, Gemini, and OpenAI come first,
and the others unfold below them. You can also add them later in
**Settings -> Models & providers**. [Model lists refresh](MODEL_DISCOVERY.md)
from most providers. Open a provider to add any other model it offers, or type a
model ID under **Advanced options** (**More options** on a phone). Eligible Macs on
macOS 26 or newer can also use Apple Intelligence for cleanup. For other
endpoints, see [Custom providers](CUSTOM_PROVIDERS.md).

One cloud provider key is enough to start dictating. You can add other keys and configure model fallbacks later in Settings. The local path needs no key.

The optional **Compare two speech models** setting uses the existing transcription fallback chain and may require keys for more than one configured cloud provider. It is disabled by default.

## Getting a key

### Groq

1. Go to [console.groq.com/keys](https://console.groq.com/keys).
2. Sign in or create a free account.
3. Click **Create API Key**.
4. Copy the key and paste it into Verenu.

### OpenAI

1. Go to [platform.openai.com/api-keys](https://platform.openai.com/api-keys).
2. Sign in to your OpenAI account.
3. Click **Create new secret key**.
4. Copy the key and paste it into Verenu.

### Google

1. Go to [aistudio.google.com](https://aistudio.google.com).
2. Sign in with your Google account.
3. Click **Get API key** -> **Create API key**.
4. Copy the key and paste it into Verenu.

### AssemblyAI

1. Open the AssemblyAI dashboard.
2. Sign in or create an account.
3. Create or copy an API key from the API keys page.
4. Paste the key into Verenu. AssemblyAI can be selected for transcription, not cleanup.

| Model | Price per hour of speech | How it works |
| --- | --- | --- |
| Universal-3.6 Pro (Sync), `universal-3-6-pro` | $0.30, with up to 100 vocabulary words | One request that answers with the text. The fastest. |
| AssemblyAI-STT-3.7, `assemblyai-stt-3-7` | $0.21, or $0.26 when Verenu sends vocabulary | Verenu uploads the recording and asks until the text is ready. Up to 1,000 vocabulary words. |
| Universal-2, `universal-2` | $0.15, or $0.20 when Verenu sends vocabulary | The same as 3.7, with up to 200 vocabulary words. |

The first two know 32 languages. In the others, AssemblyAI uses `universal-2` for the same request.

With Universal-3.6 Pro (Sync), Verenu switches to `assemblyai-stt-3-7` by itself for a recording over 20 minutes, for a language outside the 32, and when a request fails. That uses the same key and costs what that model costs, and History names the model that did the work. Your backups come after it. If AssemblyAI refuses the key, Verenu does not try it again, uses your backups from other providers, and shows the key error when there are none.

## Where to enter it

- **First run**: setup lets you choose a cloud provider and paste its key, or download models that run on your device.
- **Later**: open **Settings -> Models & providers**, choose **Add provider**, and paste a key. If the key says which provider it is from, Verenu checks it there and saves it. Otherwise it asks you which provider the key is from before sending it anywhere. The list below the field opens the page where each provider gives you a key. On a phone, choose **Connect** beside a service. Saved keys are never shown again. Open the provider to replace or remove its key.

## How keys are stored

Your API key never touches Verenu's database or settings file. It is stored using the operating system's secure credential storage:

- **Windows**: Windows Credential Manager
- **macOS**: Keychain
- **Linux**: Freedesktop Secret Service
- **Android**: Android Keystore-backed encrypted preferences; the Rust backend
  holds only an in-memory copy. See [Android](ANDROID.md).

On macOS, if you are prompted for your login password the first time Verenu saves a key, choose **Always Allow** so you are not asked again.

## Next step

With a cloud key saved, or a local model selected, continue with [Your First Dictation](FIRST_DICTATION.md).

## Related docs

<p align="center">
  <a href="INSTALL.md"><img alt="Install" src="https://img.shields.io/badge/Back-Install-7e7266"></a>
  <a href="FIRST_DICTATION.md"><img alt="First Dictation" src="https://img.shields.io/badge/Next-First%20Dictation-c44632"></a>
  <a href="DATA_AND_PRIVACY.md"><img alt="Data And Privacy" src="https://img.shields.io/badge/Data-Privacy-5b554a"></a>
  <a href="README.md"><img alt="Docs Index" src="https://img.shields.io/badge/Docs-Index-2b2422"></a>
</p>
