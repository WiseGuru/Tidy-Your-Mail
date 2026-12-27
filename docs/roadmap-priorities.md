# Roadmap priorities: the cross-item working queue

> **This is the priority queue, not the record.** [ROADMAP.md](ROADMAP.md) owns what was requested
> and what happened to it, and [closed/](closed/) owns the evidence behind anything settled. This
> file only orders the **open** work by impact and names the next concrete action each item needs,
> so a fresh session can pick up the next item without re-deriving the ranking. **Update it in the
> same change as the work it schedules; delete a row when its item closes.** A struck-through row
> is a row that should have been deleted, and this file is not where the history of its own
> reconciliations belongs (that is git history).
>
> Ordering proposed **2026-12-24**, not yet agreed with the owner; last reconciled **2026-12-27**.
>
> **Reading this file top to bottom should be reading every open thread in the project**, including
> items that live in a sprint doc or another register, because an item nobody schedules is an item
> nobody does. What that does *not* mean is that the detail moves here: each row states the rank
> and the next action, then points at the owner of the detail.

## P0: drop everything

Empty is the healthy state. An occupant here is blocking or urgent.

| # | Item | What it needs |
|---|---|---|

## P1: highest impact-per-effort

| # | Item | What it needs |
|---|---|---|
| 1 | Scam and spam rules on real mail | Check mail again, look at "Possible scams" in the app, and say which are real. [The link rule](ROADMAP.md#fr-3-flag-possible-phishing) has only been tried on invented mail |
| 2 | Gmail on Linux | Cancel a sign-in once, then finish the rest of the table in [TESTING.md](TESTING.md#state-on-linux) |

## P2: scheduled behind P1

| # | Item | What it needs |
|---|---|---|
| 3 | [FR-20](ROADMAP.md#fr-20-read-and-answer-mail-on-an-android-phone) | Try [Stage 2](android-plan.md#stages) on a phone with real accounts, by the list in [TESTING.md](TESTING.md#by-hand). AI reading, from Stage 4, is built and needs a try with a real key. Then build Stage 3, notifications. Settle row 1 first, because the phone uses the same rules |
| 4 | [FR-21](ROADMAP.md#fr-21-connect-gmail-through-its-api-on-the-phone) | Wait for FR-20, then try Google's desktop sign-in from a browser on Android |

## P3: closeout and verification debt

Items whose only remaining step is a check. `Waiting since` is the day the item started waiting
(YYYY-MM-DD); the checker flags a wait past 7 days, so run the check, then close the item or say
what it still waits on.

| # | Item | Waiting since | Check |
|---|---|---|---|
| 5 | [FR-4](ROADMAP.md#fr-4-open-a-message-from-the-reading-list) | 2026-12-24 | Open a message from the inbox, a folder and Spam in Fastmail, and from Spam in Gmail |
| 6 | [FR-3](ROADMAP.md#fr-3-flag-possible-phishing) | 2026-12-24 | "Possible scams" has no real mail, and one URLScan check works. Sender checks are mostly passes on both services |
| 7 | [FR-2](ROADMAP.md#fr-2-find-real-mail-in-spam) | 2026-12-24 | Everything under "Found in Spam" is genuine |
| 8 | [FR-9](ROADMAP.md#fr-9-list-mail-that-looks-like-spam) | 2026-12-24 | "Looks like spam" lists no wanted mail |
| 9 | [FR-11](ROADMAP.md#fr-11-say-that-a-message-isnt-a-scam-or-spam) | 2026-12-24 | Real, chosen under "Looks like spam", works on real mail, survives a new check, and can be removed |
| 10 | [FR-12](ROADMAP.md#fr-12-file-a-message-into-a-chosen-folder) | 2026-12-24 | The filing checks in [TESTING.md](TESTING.md#by-hand) pass on Fastmail and Gmail |
| 11 | [FR-1](ROADMAP.md#fr-1-separate-keys-for-reading-and-changing-mail) | 2026-12-24 | Fastmail's token page offers Email without read-only access, and the app accepts that token |
| 12 | [FR-10](ROADMAP.md#fr-10-check-qr-codes-and-known-bad-sites) | 2026-12-25 | A picture from a stranger is read in Fastmail, and Phishing.Database downloads on several days in a row |
| 13 | [FR-18](ROADMAP.md#fr-18-choose-ai-models-by-price-and-see-what-they-cost) | 2026-12-25 | The cost of a day in Settings is close to what Fireworks' own page says |
| 14 | [FR-19](ROADMAP.md#fr-19-keep-people-alerts-and-services-apart) | 2026-12-25 | On real accounts, companies are under Services you use, people are not, and "Act soon" has only real alerts |
| 15 | [FR-6](ROADMAP.md#fr-6-connect-apples-icloud-mail) | 2026-12-25 | The live check shows mostly passed sender checks, some contacts and that filing is possible, and the iCloud checks in [TESTING.md](TESTING.md#by-hand) pass |
| 16 | [FR-22](ROADMAP.md#fr-22-flag-what-a-message-is) | 2026-12-26 | The flag checks in [TESTING.md](TESTING.md#by-hand) pass on a real account, and with an AI model on, a note has only that message read again |
| 17 | [FR-23](ROADMAP.md#fr-23-move-secrets-out-of-contacts) | 2026-12-26 | `contact_check` gives few false alarms on real contacts, and the checks for contacts in [TESTING.md](TESTING.md#by-hand) pass with 1Password on each service |
| 18 | [FR-24](ROADMAP.md#fr-24-let-the-ai-write-rules-and-suggest-folders) | 2026-12-26 | The checks for rules and folders from AI in [TESTING.md](TESTING.md#by-hand) pass on a real account, and `folder_check` shows whether the AI's folders are worth keeping |
| 19 | [FR-25](ROADMAP.md#fr-25-one-mark-as-menu) | 2026-12-27 | The check of the Take action… menu in [TESTING.md](TESTING.md#by-hand) passes in the installed app |
| 20 | [FR-26](ROADMAP.md#fr-26-sort-senders-by-topic) | 2026-12-27 | The checks for topics in [TESTING.md](TESTING.md#by-hand) pass on each service, and the phone's screens build and show them |
| 21 | [FR-27](ROADMAP.md#fr-27-trash-ads-and-move-real-mail-out-of-spam) | 2026-12-27 | The checks for Trash and Move to Inbox in [TESTING.md](TESTING.md#by-hand) pass on each service |
| 22 | [FR-28](ROADMAP.md#fr-28-build-a-rule-from-a-message) | 2026-12-27 | The check of Build rule… in [TESTING.md](TESTING.md#by-hand) passes in the installed app |
| 23 | [FR-29](ROADMAP.md#fr-29-receive-new-mail-as-it-arrives) | 2026-12-27 | The checks for new mail in [TESTING.md](TESTING.md#by-hand) pass on each service, and a notification shows in the installed app |
| 24 | [FR-30](ROADMAP.md#fr-30-publish-the-app-and-let-it-update-itself) | 2026-12-27 | The first release installs on a Mac and on Linux, and updates itself to the second by the list in [TESTING.md](TESTING.md#releasing-a-version) |
