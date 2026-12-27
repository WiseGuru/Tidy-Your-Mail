# Closed items: the record behind everything already resolved

**The detail for every `FR`, `TR` and `S` that is finished.** Each closed section is its own file
under [closed/](closed/), named for its number: `closed/fr-1.md`, `closed/tr-1.md`,
`closed/s-1.md`. Sections move there verbatim when their row closes, so the live register stays a
short read while the evidence, the mechanisms and the declined options stay in the repo, where the
next person to raise the same idea will find them.

**This file is the router, and nothing more.** It maps a number to the file holding its section,
and carries no outcome, date, version or summary: each of those has exactly one owner, the register
row, and a second copy here would be a second thing to keep true.

**The tables stay where they always were.** [ROADMAP.md](ROADMAP.md) keeps its closed tables, so
"what happened to X" is still one glance at the register that owns the number. Those rows link
straight into `closed/` for the detail.

## What the archive is for, and what it is not

- **It is the durable answer to "why was this decided?"** A declined option that is not written
  down gets re-proposed; a `TR` that closed as "fixed in commit X" teaches nothing the next time a
  different symptom appears. Both survive here at full length.
- **It is not the as-built truth.** Behavior lives in the subsystem doc that owns it; a measured
  number lives with its owner and is never restated here. What a section keeps is the *request*,
  the evidence that settled it, and the reasoning.
- **It is not a place to edit.** A closed section is a historical record. If a closed decision
  turns out to be wrong, that is a new row in the live register, which links back to it; rewriting
  the section to match today's answer destroys the reason the old one was believed.
- **Nothing is renumbered, ever.** Docs, tools and code comments cite these numbers.

## Why one file per item

A single archive file grows past what one read can hold, and a generic sub-heading two sections
share (`### Sizing and traps`) collides with its twin and silently renumbers an anchor. One file
per number also settles which file a closure goes in: always its own.

## How to close something into the archive

1. Move the row to the **Closed** table in [ROADMAP.md](ROADMAP.md), with its outcome, date and
   version, following that register's closing rules.
2. Write the whole `## FR-n` section to `docs/closed/<id>.md` **unchanged**, keeping its heading
   levels exactly as they were so any link to a sub-heading still resolves, and point the table
   row's link at `closed/<id>.md`.
3. Move anything that is now as-built into the subsystem doc, which the register already requires.
   Only then is the section archive material rather than live documentation.
4. Add the row to the map below, and repoint any anchored cross-reference elsewhere in the repo,
   because the anchor moves with the section. Search for every register name, including this one.
   The drift checker and the internal-docs audit are what catch a miss.

## The map

Number order within each kind, matching the register.

### Feature requests

| # | Section |
|---|---------|
| FR-5 | [closed/fr-5.md](closed/fr-5.md) |
| FR-7 | [closed/fr-7.md](closed/fr-7.md) |
| FR-8 | [closed/fr-8.md](closed/fr-8.md) |
| FR-13 | [closed/fr-13.md](closed/fr-13.md) |
| FR-14 | [closed/fr-14.md](closed/fr-14.md) |
| FR-15 | [closed/fr-15.md](closed/fr-15.md) |
| FR-16 | [closed/fr-16.md](closed/fr-16.md) |
| FR-17 | [closed/fr-17.md](closed/fr-17.md) |

### Triage requests

| # | Section |
|---|---------|
| TR-1 | [closed/tr-1.md](closed/tr-1.md) |
| TR-2 | [closed/tr-2.md](closed/tr-2.md) |

### Security findings

| # | Section |
|---|---------|
| S-1 | [closed/s-1.md](closed/s-1.md) |
| S-2 | [closed/s-2.md](closed/s-2.md) |
| S-3 | [closed/s-3.md](closed/s-3.md) |
| S-4 | [closed/s-4.md](closed/s-4.md) |
| S-5 | [closed/s-5.md](closed/s-5.md) |
| S-6 | [closed/s-6.md](closed/s-6.md) |
| S-7 | [closed/s-7.md](closed/s-7.md) |
| S-8 | [closed/s-8.md](closed/s-8.md) |
