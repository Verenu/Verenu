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

A wrong space is easy to overlook. A wrong letter looks like damage. That is why weak evidence may add a space but may not change a letter.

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

`corpus/*.jsonl` has one scenario per line. Steps run in order:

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
