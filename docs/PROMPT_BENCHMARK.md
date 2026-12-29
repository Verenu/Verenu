# Cleanup prompt benchmark

The benchmark runs cleanup prompts and models over dictations with a known right
answer, and shows what got better and what got worse. It can use made-up cases
from this repository or your own labelled dictations.

This repository is public. Never add a real dictation to it, including to test
fixtures, issues, or pull requests. Results from your own dictations cannot be
written inside a Git checkout.

## Label your own dictations

1. Turn on **Keep every dictation** in Settings > Developer > Developer Settings.
   This also imports your existing history.
2. Open **Benchmark** in Settings > Developer. Filter by type to find hard cases:
   long rambles, self-corrections, names and jargon, lists, spoken commands, and
   speech that sounds like an instruction. The types are guesses from the wording.
3. Open a dictation, mark the cleanup good or bad, and write what it should have
   said. Include good ones, so a prompt that breaks them is caught.

You can also open **View logs** on a history entry and choose **Flag cleanup**
while developer mode is on.

Dictations imported from history do not record the cleanup level or tone, so the
form asks for them. They also lack the vocabulary and saved instructions that
were used, which makes them weaker cases.

Labels are stored with the archive and deleted with it.

## Run it

```bash
npm run benchmark:prompt -- cases --source archive
npm run benchmark:prompt -- run --model google/gemini-3.5-flash-lite --repeat 1
npm run benchmark:prompt -- run --source archive --send \
  --prompt built-in --prompt ~/prompts/shorter.txt \
  --model google/gemini-3.5-flash-lite --model openai/gpt-6-luna
```

- `--prompt built-in` is the template in this checkout. `--prompt recorded` is the
  template each dictation actually used. Dictations whose template is unknown, or is
  a built-in one from another version, are left out for every prompt in that run. Any other value is a template file with
  the placeholders described in `src-tauri/src/api/prompts/cleanup_templates.rs`.
- The first prompt is the baseline. The others are compared with it for each model.
- Each case runs three times by default, since models vary.
- Requests are built and sent by the app's own cleanup code, with the saved
  tone and level, vocabulary, and instructions of each case. It uses the API keys
  saved in Verenu.
- `--source archive` sends your dictations to the providers you name, so it needs
  `--send`. The archive is opened read-only.
- When a provider's quota is reached, the run waits up to 40 seconds and then stops
  sending to that model. The missing answers are counted as errors and as failed cases.
- Custom, local, and Apple models are not supported.

Results go to `~/.local/share/verenu-prompt-benchmark/`. `summary.md` holds the
scores. `answers.md` holds every answer with the words behind its score. The
terminal shows scores and case IDs, never dictated text.

## Held-back cases

About a third of cases are held back. The split depends only on the words, so the
same dictation always lands on the same side and cannot be moved. A normal case
whose text, or second transcript, matches a held-back case is left out.

Normal runs never use held-back cases. Tune a prompt on those runs, then score it
once with `--holdout`. That prints totals and the number of cases that got worse,
without naming them. The held-back text and answers are never written to disk. It also counts how often the set has
been used, because choosing prompts by these totals slowly fits the prompt to it.

Do not give an agent that is editing the prompt access to the archive itself. It
contains both sides. Give it `answers.md` from a normal run. The made-up
cases are public, so their split only demonstrates the process.

## Scores

Scoring uses fixed rules and does not ask another model. Every point lost names a
word.

| Score | Measures |
| --- | --- |
| Meaning kept | Share of the expected words present. Names, numbers, technical words, and negations count three times. "14th" and "fourteenth" are the same. Fillers and small words count a quarter. Spoken words that should have gone, such as an abandoned verb, lower it. |
| Nothing invented | Share of the output that you either said or expected, counting repeats |
| Formatting | Line layout, multiplied by capitals and punctuation on matching words. Commas, a semicolon for a full stop, and a full stop at the end of a line count a quarter. A lost quote mark counts one and a half. |
| Pass | Meaning at least 90%, nothing invented at least 95%, formatting at least 80%, and no name, number, technical word, or negation lost, left in, or invented. A request that never got an answer is a failure. |
| Unstable cases | Cases that passed on some runs and failed on others |
| Blocked by guard | Answers the app would reject and retry |

Latency is the time for one successful request, without the app's retries. Cost
uses the token counts from the provider and the price list used by Insights, and
says "unknown" when a price or count is missing.

Technical words are recognized by their shape, such as `user_settings.json`, or from the
vocabulary sent with the dictation. A plain lowercase term such as `kubectl` counts as an
ordinary word unless it is in your vocabulary. Made-up cases can list `terms`.

The benchmark scores the model's reply, before Verenu applies vocabulary and other fixed
steps. For a dictation marked good, the reply it came from is accepted as well as the final
text. For a bad one, write what the model should reply.

Known limits: the score compares words, so it does not see a changed word order,
and it can mark down a good rephrasing at the Strong level. A leftover "like" or
"you know" barely lowers it. Read `answers.md` before trusting a small difference.

The fixture has 36 cases. With so few, only large differences mean much. The
report gives a 95% range for each change.
