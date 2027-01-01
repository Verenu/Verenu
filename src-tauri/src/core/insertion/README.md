# Joining dictated text to the text around it

This module decides three things when Verenu pastes a dictation: whether a space goes before it, whether a space goes after it, and whether its first word starts with a capital. It never changes anything else. In a password field it changes nothing at all.

## How it decides

1. `context_probe` reads the text before the caret, after the caret, and the selection. Some apps show nothing, or show it late.
2. `shadow.rs` combines that with what Verenu itself pasted last in the same window, and rates how far the result can be trusted.
3. `place.rs` is a pure function of that caret and the payload. It answers two questions. Would a person put a space here? Does a sentence start here, go on here, or can we not tell?

| Trust | Meaning | Space | First letter |
| --- | --- | --- | --- |
| Seen | The app showed the text just now | decided | decided |
| Held | Verenu pasted it, and nobody touched keyboard or mouse since | decided | decided |
| Assumed | Verenu pasted it, and this system cannot report input | decided | lowered only when one side is visibly unfinished |
| Moved | Verenu pasted it, and there was input since | decided | unchanged |
| Unknown | Nothing usable | unchanged | unchanged |

## When the app says the field is empty

An empty answer decides the most, because it means no space and a new sentence. It is also the answer that a wrong field gives. So it counts only when nothing speaks against it:

| Situation | Treated as |
| --- | --- |
| The field with the focus in the active window is empty | Empty |
| Several windows or tabs each report a focused field, and none is marked active | Not known (`unclear_focus`) |
| The field reports nothing, but there is editable text inside it | Not known (`not_empty`) |
| Verenu pasted here, and there was no input since | Not known. Text does not leave a field by itself, however long ago the paste was. The space follows the memory, the first letter stays |
| Verenu pasted here, and there was input since | Empty. The message was probably sent or deleted |
| This system cannot report input | Empty |

A view that shows *other text* than the last paste is different. For 10 seconds it may be late, so the memory wins. After that the text counts, because it is more likely that the paste failed or changed than that the app is still late.

If a paste into an empty field fails and nobody touches anything, the next dictation there starts with a space. That is the cheaper mistake.

## Why weak evidence may not change a letter

A wrong space is easy to overlook. A wrong letter looks like damage. That is why weak evidence may add a space but may not change a letter.

## Search boxes

A search box gets the words alone. Two modules next to this one decide that:

- `core/search_field.rs` decides from what an app reports about a field whether it is a search box. A real signal, such as a search role, `type=search`, or a search landmark around the field, counts everywhere. A name or placeholder such as "Search" counts only when there is nothing better, and never in a code editor or terminal. When in doubt, the field gets normal text.
- `core/search_text.rs` removes sentence marks, the capital at the start, and line breaks. It is plain code that runs after cleanup, so every model gives the same result.

| Field | Treated as |
| --- | --- |
| Address bar, launcher, find in page, filter | Search |
| Chat, "Search or ask AI", "Ask anything" | Normal text, even with a search role |
| Replace | Normal text, because it ends up in a document |
| Code editor, terminal | Normal text, unless the field has a search role |
| Windows Start | Search. `core/injection/start_menu.rs` types into it, because activating a window closes it |

`plan_search` then only decides the space in front. There is no space behind and no capital.

## Files

| File | Content |
| --- | --- |
| `mod.rs` | The interface for the paste code, settings, and the memory's lifetime |
| `surface.rs` | Terminal, code editor, chat, or browser, from the app's name |
| `shadow.rs` | Memory per window, late views, placeholders |
| `place.rs` | Space rules, sentence rules, code and shell detection |
| `words.rs` | Whether a word is a name, and changing its first letter |
| `lang.rs` | Small words of 18 languages, and language detection |
| `lexicon.bin` | 113,000 English words with a "word", "name" and "both" flag, built by `scripts/build-insertion-lexicon.py` |
| `corpus.rs`, `corpus/` | The test scenarios |

## Privacy

The memory holds at most 200 bytes of Verenu's own output for each of at most eight windows. It stays in RAM and is dropped after two hours without use. Text that an app shows is not kept, only a 64-bit fingerprint of it. Nothing from a password field is kept. Logs name the decision, never the text. `input_activity` learns that there was input, not which key or where.

## Tests

```bash
npm run cargo -- test --manifest-path src-tauri/Cargo.toml --lib insertion:: -- --nocapture
```

`corpus/*.jsonl` has one scenario per line. Steps run in order. A `say` step can have `"shown":["left","right"]`, which is what the app reports there instead of the truth.


| Step | Meaning |
| --- | --- |
| `{"at":["left","right"],"sel":"…"}` | The caret is between these texts, with an optional selection |
| `{"type":"…"}`, `{"key":"backspace","n":3}` | The user types |
| `{"win":"B"}`, `{"wait":60}`, `{"clear":true}` | Another window, seconds pass, the app empties the field |
| `{"say":"…","want":["…"],"blind":["…"]}` | A dictation, every acceptable result, and the acceptable results when the app hides its text (an empty list when nobody could know, so it does not count) |

`unseen.jsonl` was written by agents that had not seen the engine, before it was scored on them. The other files were used to build it, so their pass rate says less about new text.

Each scenario runs in up to five modes: the app shows everything, one paragraph, or the text from before the last paste, or it hides the text with or without a sign of input.

`corpus/known_misses.txt` lists what is still wrong and why. The test fails for a miss that is not listed, and for a listed one that starts to pass. To see one scenario, set `VERENU_CORPUS_SHOW` to its ID.

When a dictation goes wrong, add it as a scenario first. Prefer a rule about kinds of words or marks over a list of examples.
