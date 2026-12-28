# Custom providers

Open **Settings > Models & providers > Add another service** in the desktop app. Pick a service and paste its key, or choose **Use your own address** to enter everything yourself. The list covers popular cloud APIs, Anthropic-style endpoints, and local servers such as Ollama, LM Studio, llama.cpp, and vLLM. Picking one fills in the address, format, tasks, and a suggested model, which you can change under **More options**. The new service then appears on the page with a **Use** button. Verenu does not test or support these vendors, and model IDs change, so check the vendor's docs. For your own address, give it a name, enter the address, and say what to use it for. Include the API version prefix, such as `https://api.example.com/v1`. Verenu appends the task path.

The format is under **More options**.

| Format | Transcription path | Cleanup path |
| --- | --- | --- |
| OpenAI compatible | `/audio/transcriptions`, multipart audio | `/chat/completions` |
| Anthropic compatible | Not supported | `/messages` |
| xAI compatible | `/stt`, multipart audio | `/chat/completions` |

Enter at least one model for each task. These IDs belong to your endpoint. Verenu does not discover or verify their capabilities. Choose them in **Settings > Models & providers** with **Change** beside Speech or Cleanup, where they appear under your provider's name. They can also be used as backups.

Paste the API key while adding the service, or edit the service to add it later. A failed `/models` check can be inconclusive when the endpoint does not implement model listing. A definitive authentication rejection prevents saving the key, and a new service is then not added. Keys remain in the operating system's credential store and are never returned to the UI. Leave the key empty for an address that needs none.

**More options** also allows a custom API key header, non-secret extra headers as a JSON object with string values, and extra JSON fields in cleanup requests. A custom key header receives the raw key. Leave it blank for bearer authentication on OpenAI and xAI compatible endpoints, or `x-api-key` on Anthropic compatible endpoints. Do not put credentials in extra headers. Core request fields, including model, messages, system prompt, token limits, tools, and streaming, cannot be overridden.

For a service from the list, the dialog names the host that receives your dictated audio and text. HTTPS is required for public endpoints. Plain HTTP is allowed for localhost and private network addresses. Requests never follow redirects and custom JSON responses are limited to 4 MB. Custom endpoint error bodies are discarded without logging their contents.

Renaming keeps the provider's identity and saved key. Changing the address, format, or key header requires entering the key again when one is already saved. Removing a provider clears its key, removes its selected models, and promotes the next fallback or the standard Groq model.

Provider definitions are included in settings backups without keys. They do not sync over LAN. This editor supports the three protocols above; arbitrary request templates and code-block import are separate future work.
