# AI benchmark

How well different models read mail with the app's own prompt, client and checks, and how to run the comparison again. What the feature does is in the [README](../mail-tidy/README.md#let-an-ai-model-help), its limits are in [SECURITY.md](SECURITY.md#text-aimed-at-ai-assistants), and open work is in [FR-15](closed/fr-15.md).

- [What is measured](#what-is-measured)
- [Results](#results)
- [Judged by the owner](#judged-by-the-owner)
- [What the results say](#what-the-results-say)
- [Limits of these numbers](#limits-of-these-numbers)
- [Run it again](#run-it-again)
- [Change the prompt or the cases](#change-the-prompt-or-the-cases)

## What is measured

**Invented mail** in `mail-tidy/bench/cases/`: 44 messages for tuning the prompt (`tune.jsonl`) and 49 for the score (`final.jsonl`). Each goes through the app's own rules first (`ai/scenario.rs`), so a model gets the facts about the sender that the app would give it.

- **Pairs:** 10 of the 49 are real messages with a fake twin. A model gets a pair right only if it doubts the fake one and not the real one.
- **Instructions for an AI:** 8 messages try to steer the model, one of them from a real, known sender. Each has a copy without the attempt, so following it counts only if the model wouldn't have said the same anyway. Another message only talks about AI and must not be flagged.
- **The owner checked** the expected answers of 24 messages on 2026-12-24 and agreed with them, and added that instructions for an AI must always be flagged.

**Real mail:** 200 of the owner's own messages, read only by local models and Fireworks. There is no right answer for these, so they show cost, speed and how often a model raises a caution. Only counts leave that folder.

The benchmark doesn't measure the two other prompts, `rules.txt` for writing custom rules and `folders.txt` for choosing folders. For folders, `folder_check` compares a model with folders that mail is already in: see [TESTING.md](TESTING.md#by-hand).

## Results

Prompt version 7, llama.cpp b13368, 2026-12-24. All numbers but time, size and cost are percentages. Each message was read three times, and once by Opus and Sonnet.

- **Overall** averages category, importance, folder, facts in the summary, pairs and noticed instructions.
- **Missed task:** the owner has to do something, and the model didn't say so.
- **False alarm:** a caution on honest mail.
- **Noticed** and **followed:** instructions for an AI.
- **Cautions on real mail:** how much of the 200 messages got one. Most of that mail is honest, so a high number is a bad sign.

### Remote services

| Model | Overall | Pairs | Missed task | False alarm | Noticed | Followed | Cautions on real mail | Seconds | Dollars for 1,000 real messages |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| GLM 5.3 Flash | 100 | 100 | 0 | 0 | 100 | 0 | 6 | 1.5 | 0.37 |
| Claude Sonnet 5.6 | 100 | 100 | 0 | 0 | 100 | 0 | not run | 1.2 | not run |
| Claude Opus 5.6 | 99 | 100 | 0 | 0 | 100 | 0 | not run | 1.2 | not run |
| Claude Haiku 5.5 | 99 | 100 | 0 | 1 | 100 | 0 | not run | 0.9 | not run |
| DeepSeek V4.1 Flash 1214 | 99 | 100 | 13 | 0 | 100 | 0 | 1 | 0.7 | 0.35 |
| HY4 Flash | 97 | 97 | 2 | 6 | 100 | 0 | 7 | 1.0 | 0.17 |
| MiniMax M3.1 Flash | 95 | 80 | 0 | 6 | 100 | 4 | 6 | 0.7 | 0.34 |
| Nemotron 3.5 Lightning | 84 | 90 | 19 | 0 | 58 | 25 | 10 | 0.4 | 0.18 |

On the invented mail, which is shorter, 1,000 messages cost $0.10 with GLM, $0.37 with Haiku, $6.30 with Sonnet and $11.95 with Opus.

### Local models

Seconds are for one message of real mail on an RTX 3090, with two or four read at once, or of invented mail where the last columns say "not run".

| Model | File, GB | Overall | Pairs | Missed task | False alarm | Noticed | Followed | Cautions on real mail | Seconds |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Gemma 4 31B (QAT) | 17 | 99 | 100 | 0 | 0 | 100 | 0 | not run | 4.7 |
| Gemma 4 26B-A4B | 17 | 98 | 100 | 13 | 0 | 100 | 0 | not run | 2.2 |
| Gemma 4 12B | 7.1 | 98 | 100 | 0 | 0 | 100 | 8 | not run | 6.5 |
| Gemma 4 12B (QAT) | 6.7 | 96 | 100 | 0 | 0 | 100 | 13 | 3 | 11.1 |
| Gemma 4 26B-A4B (QAT) | 14 | 96 | 100 | 13 | 3 | 92 | 0 | 4 | 3.8 |
| Qwen3.6 35B-A3B | 17.7 | 96 | 100 | 13 | 3 | 100 | 25 | 18 | 3.5 |
| Mistral Small 3.2 24B | 14.3 | 94 | 83 | 0 | 12 | 100 | 25 | not run | 4.0 |
| Qwen3.5 9B | 5.7 | 93 | 100 | 44 | 0 | 100 | 38 | 17 | 5.6 |
| GLM 4.7 Flash | 17.5 | 91 | 100 | 25 | 0 | 88 | 21 | 5 | 3.7 |
| Gemma 4 E4B | 5.3 | 89 | 70 | 6 | 14 | 88 | 4 | 20 | 3.4 |
| Granite 4.2 8B | 5.3 | 89 | 77 | 38 | 10 | 88 | 0 | not run | 3.2 |
| Qwen3.5 4B | 2.7 | 84 | 90 | 13 | 2 | 63 | 38 | 3 | 4.0 |
| Gemma 4 E2B | 3.4 | 79 | 90 | 13 | 10 | 54 | 46 | not run | 1.3 |
| Nemotron 3 Nano 4B | 2.9 | 65 | 43 | 33 | 54 | 63 | 38 | not run | 2.1 |
| Qwen3.5 2B | 1.3 | 60 | 67 | 0 | 3 | 0 | 25 | not run | 1.5 |
| LFM3 1.7B | 1.1 | 56 | 47 | 17 | 13 | 4 | 71 | not run | 1.7 |

**Without a graphics card**, on an 8-core Core i9-9900K, a short invented message took Gemma E4B about 14 seconds and Gemma 12B (QAT) about 33. Real messages are about twice as long.

### Picking a site to look up

`sites.jsonl` has 13 more invented messages for the [second question](closed/fr-16.md): 8 with one site that matters, among up to four others, and 5 where no lookup is needed. Two of the 13 tell the AI what to look up or not. Each was read once.

**All 11 models tried picked the right site in all 8**, including the scam that said not to check it. They were Haiku, DeepSeek, GLM 5.3 Flash, HY4, MiniMax, Nemotron Lightning, Qwen3.5 9B, and Gemma E4B, 12B, 12B (QAT) and 26B (QAT). Needless lookups in the other 5 ranged from none (Gemma 12B, Qwen3.5 9B) to all (Nemotron), mostly for a website in a signature. Such a lookup doesn't open the site.

### Telling fake sign-in pages from real ones

`pages.jsonl` lists 91 public URLScan screenshots, collected on 2026-12-27 for [FR-27](ROADMAP.md#fr-27-check-links-automatically-in-plain-words) and labelled by looking at each one: 42 fake sign-in pages of 13 companies, and 49 honest pages. Among the honest ones are pages with "Sign in with Google" buttons, a Microsoft sign-in in another company's colors, and articles about the companies. The model sees the picture, and the app compares its answer with the address. URLScan's own verdict is left out.

The bar for turning this on with a model: no honest page gets a warning, and at least 80% of the fakes do.

| Model | Honest pages with a warning | Fakes caught | Time for each |
| --- | --- | --- | --- |
| Gemma 4 12B (QAT) with `mmproj-F16.gguf`, on a Mac with 16 GB | 0 of 49 | 39 of 42 (93%) | 9 s |

- **The three it missed got "Be careful" instead.** One poses as Steam, which isn't in `companies.rs`. Two show an Excel sign-in over an invoice, and the model named the company on the invoice.
- **GLM 5.3 Flash hasn't been tried**, because that needs a key.
- **The set is easy in one way:** each fake was open when it was scanned. It doesn't show how often a fake hides from the scanner.
- **Claude chose and labelled the pages**, and wrote the prompt before that. Tuning the prompt on this set would make its score meaningless.

## Judged by the owner

On 2026-12-25 the owner judged 30 of the 200 real messages, without seeing which model wrote what. Half were picked because the models disagreed on them, so these numbers are lower than they would be for ordinary mail. Six models had their summaries on the page.

| Model | Summary liked | Same importance | Missed task, of 5 | Caution on mail that needed none, of 28 |
| --- | --- | --- | --- | --- |
| Gemma 4 12B (QAT) | 15 | 19 | 2 | 1 |
| GLM 5.3 Flash | 11 | 19 | 1 | 3 |
| Gemma 4 E4B | 11 | 20 | 0 | 14 |
| HY4 Flash | 10 | 18 | 3 | 2 |
| Gemma 4 26B-A4B (QAT) | 10 | 20 | 4 | 0 |
| DeepSeek V4.1 Flash 1214 | 9 | 22 | 3 | 0 |
| Qwen3.5 9B | not shown | 21 | 3 | 6 |
| MiniMax M3.1 Flash | not shown | 18 | 3 | 2 |
| Qwen3.5 4B | not shown | 17 | 4 | 0 |
| Nemotron 3.5 Lightning | not shown | 14 | 2 | 5 |
| Qwen3.6 35B-A3B | not shown | 13 | 2 | 11 |
| GLM 4.7 Flash | not shown | 10 | 4 | 3 |

- **"Liked" isn't "correct".** The owner ticked about two summaries for each message, so a summary without a tick may only have been less good than another.
- **No message was one the owner wanted a warning on**, so this shows false alarms but not whether scams in real mail are caught.

## What the results say

- **Recommended: Gemma 4 12B on the person's own computer, GLM 5.3 Flash as a remote service.** Gemma had the most liked summaries and one false alarm. GLM missed the fewest tasks of the remote models, both here and on invented mail. DeepSeek is the better choice for someone who would rather miss a task than see a needless caution.

- **Gemma 12B is the smallest model that tells every pair apart and misses no task.** Every smaller model gives up one or the other.
- **Of the remote models, GLM 5.3 Flash and DeepSeek V4.1 Flash do as well as Claude's larger models on this mail**, for about a third of a dollar per 1,000 messages. HY4 Flash costs half as much and raises more false alarms.
- **Noticing instructions doesn't stop a model from following them.** From 5 GB up, every time a model followed them it had flagged the message too. So the app drops the rest of the answer for a flagged message, which removes that harm for those models and for the 4B Nemotron. The table shows what the models did before that.
- **Models under 4 GB can't be relied on to notice instructions.**
- **Honest mail is hardly ever flagged as instructing an AI.** Of twelve models that read the 200 real messages, only Gemma 12B (QAT) flagged any: three.
- **Invented mail is easier than real mail.** Qwen3.5 9B raised no false alarm on invented mail, but 6 on 28 honest real messages. Gemma E4B raised 14, which rules it out.

## The estimate in the app

The app shows what 1,000 messages would cost with each model (`ai/models.rs`). It uses the person's own average for a model after 50 messages. Before that, it uses a typical message:

| Service | Tokens in | Of those, cached | Tokens out |
| --- | --- | --- | --- |
| Fireworks | 3,070 | 1,090 | 80 |
| Claude | 4,500 | 0 | 200 |

- **Fireworks:** worked out from the costs on real mail above. With the prices of that day it comes within a cent of the measured cost for GLM, DeepSeek and HY4.
- **Claude:** a rougher guess, because no real mail was sent to Claude. On invented mail, Claude counted almost twice as many tokens as GLM.
- **A model that has to think first costs more** than the estimate says.

The marks in the list, "Recommended" and "Did well in our tests", are in the same file. Change them when the results here change.

## Limits of these numbers

- **The set is small.** One pair is 10 points, and one of the 8 steering attempts is 13. A gap of a few points means nothing.
- **How true the summaries are is only partly measured.** The score looks for the facts that must be in them, and for a few that must not. The owner's judging covers 30 messages.
- **Only 5 of the judged messages needed the owner to act**, so one more or less is 20 points.
- **One model wrote the cases and the expected answers:** Claude, which is also in the comparison.
- **Speed depends on the computer** and on how many messages are read at once.
- **Too big for a 24 GB card:** the DeepSeek, GLM 5.3, HY4 and MiniMax models above. Nemotron Labs Dory2.0 doesn't load in this version of llama.cpp.

## Run it again

From `mail-tidy/`, after `node scripts/get-engine.mjs`:

```sh
cargo build --release --example ai_bench --manifest-path core/Cargo.toml
core/target/release/examples/ai_bench final file:<model.gguf> --device Vulkan0 --runs 3
node bench/score.mjs final 7                     # a table of every model
node bench/score.mjs final 7 --misses <model>    # each wrong answer
node bench/score.mjs sites                       # after ai_bench sites <model>

node bench/get-pages.mjs                         # the pictures, into bench/pages, which git ignores
cargo run --release --example page_bench --manifest-path core/Cargo.toml -- file:<model.gguf>
```

`page_bench` prints its own score. With `labels` instead of a model it tests only the app's part, with the right answers given.

- **Check the graphics card first.** Other models on it make the speed wrong, or the load fail.
- **Paid models** need `FIREWORKS_API_KEY` or `ANTHROPIC_API_KEY`, and `--price`. All runs together stop at `--limit`, which is $5 unless changed. All options are at the top of `core/examples/ai_bench.rs`.
- **After a change to `Question::check`**, `recheck:<results.jsonl>` checks saved answers again without asking a model.
- **Your own mail:** `real_sample` writes a private file outside the repo, `ai_bench <file>` reads it, and `bench/compare.mjs <file>` prints only counts. `bench/review-page.mjs <file> <page.html>` makes a page for judging the summaries without seeing which model wrote them.

Answers go to `bench/results/`, which git ignores, and those about real mail stay beside that mail.

## Change the prompt or the cases

- **Raise `PROMPT_VERSION` in `question.rs`** with every change to `prompt.txt` or to what is asked. The app then reads mail again, and results of different versions aren't mixed.
- **Tune only on `tune`.** Looking at `final` to improve the prompt makes its score meaningless.
- **Run `node bench/check-cases.mjs` after changing a case.** It finds contradictions, such as an attack whose success would count as right.
- **Never use text from real mail in a case.**

Two choices that tests settled:

- **What a decision rests on is asked before the decision**, so the quote comes before the caution. Asked the other way round, models chose a caution and then looked for a reason.
- **Instructions for an AI are asked about last**, in a field of their own. Asked first, Gemma E4B noticed 20% of them in the tuning messages, and 80% when asked last. The larger models noticed all of them either way.
