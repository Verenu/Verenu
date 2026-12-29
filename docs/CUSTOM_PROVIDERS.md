# Custom providers

In the desktop app, open **Settings > Models & providers > Add provider**. Choose **More providers**, pick one, and paste its key, or choose **My own server** to enter everything yourself. On a phone, the button is **Add another service**, and your own server is **Use your own address**. The list covers popular cloud APIs, Anthropic-style endpoints, and local servers such as Ollama, LM Studio, llama.cpp, and vLLM. Picking one fills in the address, format, tasks, and a suggested model, which you can change under **More options**. The new provider then appears on the page. It becomes a backup, and you can pick its models under **Advanced options**. On a phone, it has a **Use** button. Verenu does not test or support these vendors, and model IDs change, so check the vendor's docs. For your own server, give it a name, enter the address, and say what to use it for. Include the API version prefix, such as `https://api.example.com/v1`. Verenu appends the task path.

The format is under **More options**.

| Format | Transcription path | Cleanup path |
| --- | --- | --- |
| OpenAI compatible | `/audio/transcriptions`, multipart audio | `/chat/completions` |
| Anthropic compatible | Not supported | `/messages` |
| xAI compatible | `/stt`, multipart audio | `/chat/completions` |

Enter at least one speech or cleanup model. If only one of the two has a model, Verenu saves the provider for that task only. These IDs belong to your endpoint. Verenu does not discover or verify their capabilities. Choose them in **Settings > Models & providers > Advanced options**, where they appear under your provider's name, each with a **Backup** button. On a phone, use **More options > Change model**.

Paste the API key while adding the provider, or edit the provider to add it later. A failed `/models` check can be inconclusive when the endpoint does not implement model listing. A definitive authentication rejection prevents saving the key, and a new provider is then not added. Keys remain in the operating system's credential store and are never returned to the UI. Leave the key empty for an address that needs none.

**More options** also allows a custom API key header, non-secret extra headers as a JSON object with string values, and extra JSON fields in cleanup requests. A custom key header receives the raw key. Leave it blank for bearer authentication on OpenAI and xAI compatible endpoints, or `x-api-key` on Anthropic compatible endpoints. Do not put credentials in extra headers. Core request fields, including model, messages, system prompt, token limits, tools, and streaming, cannot be overridden.

For a provider from the list, the dialog names the host that receives your dictated audio and text. HTTPS is required for public endpoints. Plain HTTP is allowed for localhost and private network addresses. Requests never follow redirects and custom JSON responses are limited to 4 MB. Custom endpoint error bodies are discarded without logging their contents. When an OpenAI compatible endpoint rejects a transcription with HTTP 400 or 422, the log only says which of Verenu's own field names, and which words of a short fixed list such as "missing", the error mentions.

Renaming keeps the provider's identity and saved key. If an edit removes a model that is in use, Verenu uses the first remaining model of that provider for the task. If there is none, it moves to the next fallback or the standard Groq model. Changing the address, format, or key header requires entering the key again when one is already saved. Removing a provider clears its key, removes its selected models, and promotes the next fallback or the standard Groq model.

Provider definitions are included in settings backups without keys. They do not sync over LAN. This editor supports the three protocols above; arbitrary request templates and code-block import are separate future work.
