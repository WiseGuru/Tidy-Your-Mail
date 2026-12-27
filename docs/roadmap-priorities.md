# Roadmap priorities: the cross-item working queue

> **This is the priority queue, not the record.** [ROADMAP.md](ROADMAP.md) owns what was requested
> and what happened to it, and [closed/](closed/) owns the evidence behind anything settled. This
> file only orders the **open** work by impact and names the next concrete action each item needs,
> so a fresh session can pick up the next item without re-deriving the ranking. **Update it in the
> same change as the work it schedules; delete a row when its item closes.** A struck-through row
> is a row that should have been deleted, and this file is not where the history of its own
> reconciliations belongs (that is git history).
>
> Ordering proposed **2026-12-24**, not yet agreed with the owner; last reconciled **2026-12-26**.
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
| 1 | Scam and spam rules on real mail | Run the [live check](../mail-tidy/README.md#check-a-real-account-from-the-terminal) on both services, and lower the weight of any reason that lists real mail as a possible scam |
| 2 | Fastmail in the app on Linux | Try Disconnect, the last step in [TESTING.md](TESTING.md#state-on-linux) |
| 3 | Gmail on Linux | Finish the by-hand list in [TESTING.md](TESTING.md#state-on-linux). |
| 4 | Doc-sync rules | Set up `.docs-sync.json` with the `docs-infra` skill, now that files are tracked |

## P2: scheduled behind P1

| # | Item | What it needs |
|---|---|---|
| 5 | Code audit | Run the `code-audit` skill in a new session |
| 6 | [FR-6](ROADMAP.md#fr-6-connect-apples-icloud-mail) | Read the sender check's name from a real iCloud message, then build the read-only IMAP client |
| 7 | [FR-20](ROADMAP.md#fr-20-move-secrets-out-of-contacts) | Build the scan alone, then count its false alarms on real contacts |

## P3: closeout and verification debt

Items whose only remaining step is a check. `Waiting since` is the day the item started waiting
(YYYY-MM-DD); the checker flags a wait past 7 days, so run the check, then close the item or say
what it still waits on.

| # | Item | Waiting since | Check |
|---|---|---|---|
| 8 | [FR-4](ROADMAP.md#fr-4-open-a-message-from-the-reading-list) | 2026-12-24 | Open a message from the inbox, a folder and Spam in Fastmail, and from Spam in Gmail |
| 9 | [FR-3](ROADMAP.md#fr-3-flag-possible-phishing) | 2026-12-24 | "Sender checks" in the live check are mostly passes, "Possible scams" has no real mail, and one URLScan check works |
| 10 | [FR-2](ROADMAP.md#fr-2-find-real-mail-in-spam) | 2026-12-24 | Everything under "Found in Spam" is genuine |
| 11 | [FR-9](ROADMAP.md#fr-9-list-mail-that-looks-like-spam) | 2026-12-24 | "Looks like spam" lists no wanted mail |
| 12 | [FR-8](ROADMAP.md#fr-8-mark-a-sender-as-known) | 2026-12-24 | A marked person moves to Others you know at once, and back once the mark is removed |
| 13 | [FR-5](ROADMAP.md#fr-5-see-several-accounts-at-once) | 2026-12-24 | The saved sign-in carries over, two real accounts share the lists, and disconnecting one leaves the other |
| 14 | [FR-7](ROADMAP.md#fr-7-settings-panel) | 2026-12-24 | Each setting works in the app, including adding and removing a real URLScan key |
| 15 | [FR-11](ROADMAP.md#fr-11-say-that-a-message-isnt-a-scam-or-spam) | 2026-12-24 | Not a scam and Not spam work on real mail, survive a new check, and can be undone |
| 16 | [FR-13](ROADMAP.md#fr-13-one-screen-for-all-real-mail) | 2026-12-24 | Done and Later clear real mail from the list, survive a new check, and change nothing in the mail service |
| 17 | [FR-12](ROADMAP.md#fr-12-file-a-message-into-a-chosen-folder) | 2026-12-24 | The filing checks in [TESTING.md](TESTING.md#by-hand) pass on both services |
| 18 | [FR-1](ROADMAP.md#fr-1-separate-keys-for-reading-and-changing-mail) | 2026-12-24 | Fastmail's token page offers Email without read-only access, and the app accepts that token |
| 19 | [FR-14](ROADMAP.md#fr-14-make-more-room-for-mail) | 2026-12-24 | The layout checks in [TESTING.md](TESTING.md#by-hand) pass with real accounts |
| 20 | [FR-16](ROADMAP.md#fr-16-let-the-ai-use-urlscan) | 2026-12-25 | With a real URLScan key, a doubtful message gets a result or a suggestion, and no new scan appears in the URLScan account |
| 21 | [FR-15](ROADMAP.md#fr-15-let-an-ai-model-read-listed-mail) | 2026-12-25 | The AI reading checks in [TESTING.md](TESTING.md#by-hand) pass with a model file, an own server and a remote service |
| 22 | [FR-10](ROADMAP.md#fr-10-check-qr-codes-and-known-bad-sites) | 2026-12-25 | In the live check, neither list nor the QR code sign flags real mail, and Alerts counts pictures as read on both services |
| 23 | [FR-17](ROADMAP.md#fr-17-use-the-same-setup-on-several-devices) | 2026-12-25 | A real setup opens on a second computer, once with sign-ins and once without |
| 24 | [FR-18](ROADMAP.md#fr-18-choose-ai-models-by-price-and-see-what-they-cost) | 2026-12-25 | The cost of a day in Settings is close to what Fireworks' own page says |
| 25 | [FR-19](ROADMAP.md#fr-19-keep-people-alerts-and-services-apart) | 2026-12-25 | On real accounts, companies are under Services you use, people are not, and "Act soon" has only real alerts |
