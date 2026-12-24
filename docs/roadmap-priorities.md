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
| 1 | Fastmail in the app on Linux | Try Disconnect, the last step in [TESTING.md](TESTING.md#state-on-linux) |
| 2 | Gmail on Linux | Finish the by-hand list in [TESTING.md](TESTING.md#state-on-linux). Check on a real account that counting Promotions as mailing list mail clears the careful list without hiding anything important |
| 3 | First commit | Owner's go-ahead. The code audit and the doc-sync rules both need tracked files |

## P2: scheduled behind P1

| # | Item | What it needs |
|---|---|---|
| 4 | Code audit | Run the `code-audit` skill in a new session, after the first commit |
| 5 | How much mail to read can only be chosen while connecting | Decide whether to add it to the main window. Today, changing it means disconnecting, which deletes Gmail's saved details and downloads them again |
| 6 | [FR-1](ROADMAP.md#fr-1-separate-keys-for-reading-and-changing-mail) | Nothing until the app is allowed to change mail |

## P3: closeout and verification debt

Items whose only remaining step is a check. `Waiting since` is the day the item started waiting
(YYYY-MM-DD); the checker flags a wait past 7 days, so run the check, then close the item or say
what it still waits on.

| # | Item | Waiting since | Check |
|---|---|---|---|
| 7 | [FR-4](ROADMAP.md#fr-4-open-a-message-from-the-reading-list) | 2026-12-24 | Open a message from the inbox, a folder and Spam, in both services |
| 8 | [FR-3](ROADMAP.md#fr-3-flag-possible-phishing) | 2026-12-24 | "Sender checks" in the live check are mostly passes, "Possible scams" has no real mail, and one URLScan check works |
| 9 | [FR-2](ROADMAP.md#fr-2-find-real-mail-in-spam) | 2026-12-24 | Everything under "Found in Spam" is genuine |
