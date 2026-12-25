# Roadmap priorities: the cross-item working queue

> **This is the priority queue, not the record.** [ROADMAP.md](ROADMAP.md) owns what was requested
> and what happened to it, and [closed/](closed/) owns the evidence behind anything settled. This
> file only orders the **open** work by impact and names the next concrete action each item needs,
> so a fresh session can pick up the next item without re-deriving the ranking. **Update it in the
> same change as the work it schedules; delete a row when its item closes.** A struck-through row
> is a row that should have been deleted, and this file is not where the history of its own
> reconciliations belongs (that is git history).
>
> Ordering proposed **2026-12-24**, not yet agreed with the owner; last reconciled **2026-12-24**.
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
| 7 | [FR-10](ROADMAP.md#fr-10-check-qr-codes-and-known-bad-sites) | Decide whether either idea is wanted |
| 8 | [FR-12](ROADMAP.md#fr-12-file-a-message-into-a-chosen-folder) | Decide whether the app may change mail; if so, agree the buttons and folder choice |
| 9 | [FR-1](ROADMAP.md#fr-1-separate-keys-for-reading-and-changing-mail) | Nothing until FR-12 is decided |

## P3: closeout and verification debt

Items whose only remaining step is a check. `Waiting since` is the day the item started waiting
(YYYY-MM-DD); the checker flags a wait past 7 days, so run the check, then close the item or say
what it still waits on.

| # | Item | Waiting since | Check |
|---|---|---|---|
| 10 | [FR-4](ROADMAP.md#fr-4-open-a-message-from-the-reading-list) | 2026-12-24 | Open a message from the inbox, a folder and Spam in Fastmail, and from Spam in Gmail |
| 11 | [FR-3](ROADMAP.md#fr-3-flag-possible-phishing) | 2026-12-24 | "Sender checks" in the live check are mostly passes, "Possible scams" has no real mail, and one URLScan check works |
| 12 | [FR-2](ROADMAP.md#fr-2-find-real-mail-in-spam) | 2026-12-24 | Everything under "Found in Spam" is genuine |
| 13 | [FR-9](ROADMAP.md#fr-9-list-mail-that-looks-like-spam) | 2026-12-24 | "Looks like spam" lists no wanted mail |
| 14 | [FR-8](ROADMAP.md#fr-8-mark-a-sender-as-known) | 2026-12-24 | A marked sender moves to people you know at once, and back once the mark is removed |
| 15 | [FR-5](ROADMAP.md#fr-5-see-several-accounts-at-once) | 2026-12-24 | The saved sign-in carries over, two real accounts share the lists, and disconnecting one leaves the other |
| 16 | [FR-7](ROADMAP.md#fr-7-settings-panel) | 2026-12-24 | Each setting works in the app, including adding and removing a real URLScan key |
| 17 | [FR-11](ROADMAP.md#fr-11-say-that-a-message-isnt-a-scam-or-spam) | 2026-12-24 | Not a scam and Not spam work on real mail, survive a new check, and can be undone |
| 18 | [FR-13](ROADMAP.md#fr-13-one-screen-for-all-real-mail) | 2026-12-24 | Done and Later clear real mail from the list, survive a new check, and change nothing in the mail service |
