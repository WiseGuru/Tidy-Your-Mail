# Roadmap: feature, triage and security items

Standing register of **requested but unbuilt** work, with the date each item was requested and the
version it shipped in. It is the durable record of *what was asked for and what happened to it*,
including the items deliberately declined.

Three kinds of item, **numbered separately** because the number is what every cross-reference in
the repo cites. Numbers are never reused or renumbered, even when a row is struck.

- **FR-n, feature request.** Something the project does not do. The open question is *whether to
  build it*; the section below the table holds the sizing, the traps and the declined options.
- **TR-n, triage request.** Shipped behavior is wrong **and the cause is not yet known**. The open
  question is *what is actually happening*. A TR closes when it is diagnosed: into a fix, into an
  FR when the answer is "we never built that", or into a decline with the mechanism written down.
- **S-n, security finding.** A way this project could expose user data or secrets. The open
  question is *what to do about the risk*, which is not always "fix": a finding can close as
  **Accepted** with the reason recorded.

Scope boundaries, so this doc does not become the place everything lands:

- **Not the in-flight plan.** Work already designed and partly built lives in its own sprint doc,
  deleted when its workstreams land. This file survives the whole project.
- **Not a bug list.** A defect whose cause is known is fixed, not filed. The two exceptions above
  earn their rows by being something other than a fix: a TR is a research task, an S is a risk
  disposition. An S that will simply be fixed still gets a row, because the register must be able
  to say whether the project is *currently* exposed.
- **Not the as-built truth.** Once a request ships, the behavior is documented in the subsystem
  doc; the row here keeps only the request, the date and the version.
- **Not the closed detail.** Every table stays here, open and closed alike, so this file remains
  the index for every number. What leaves is the **section** under a closed row: it moves verbatim
  to its own file under [closed/](closed/), which the row links to and
  [CLOSED_ITEMS.md](CLOSED_ITEMS.md) routes by number. The sections remaining below the tables are
  therefore exactly the live ones, and **reading this file top to bottom is reading the work that
  is still open**. That is a property to preserve, not a coincidence.

## How to use it

- **Adding**: append a row to the matching **Open** table and a `## FR-n: title` section below with
  enough context that a fresh session can start from it. Requested date is the day the request was
  made, absolute.
- **Shipping**: move the row to the **Closed** table, set `Closed` to the day the closing condition
  was confirmed (the evidence checked, or the owner's ruling), and `Version` to the project version
  at the commit that shipped the work. Move the detail that is now as-built into the subsystem doc,
  then write what is left of the section to `docs/closed/<id>.md` unchanged and repoint the row's
  link at it. Full procedure: [CLOSED_ITEMS.md](CLOSED_ITEMS.md).
- **A closure commit is docs-only**: the register, the archive, the router, the queue and the
  as-built doc edits, never code and never another item's work, so `git log --grep` on an id finds
  its closure and nothing else.
- **Built but not yet verified**: when an item's only remaining step is a check (a nightly, a
  listen, an owner's read), its queue row moves to the verification tier with the date it started
  waiting and the observable check. The checker flags a wait past a week, so a passed check never
  sits unrecorded.
- **Declining**: move the row to **Closed** with the outcome `Declined`, and keep the reasoning in
  the section, which travels to [closed/](closed/) with it. A closed-off option that is not written
  down gets re-proposed, so a decline is archived at full length rather than summarised into its
  row.
- **Answering a question rather than building**: same move, outcome `Resolved` or `Done`. A request
  that closed without changing the project has no version, so `Version` reads `n/a`.
- **Closing a TR**: record the **mechanism**, not just the fix. A TR that closes as "fixed in
  commit X" teaches nothing the next time a different symptom appears; one that closes on the named
  mechanism is what stops the second report being a second investigation. When a TR resolves into
  new work, close it with a pointer to the FR rather than growing into one.
- **Closing an S**: the outcome is `Fixed`, `Accepted` or `Declined`, and **`Accepted` must carry
  the reason and the mitigation that makes it acceptable**. An `Accepted` row is never deleted.
  Severity is the reviewer's call at the time and is not revised to match the outcome: a High that
  closes as Accepted is a High we chose to live with.
- **Severity**, so it means the same thing twice: **High** is user data or a
  credential leaving this computer and the mail service, or mail being lost, in ordinary use. **Medium** is the
  same exposure requiring an unusual condition, or a missing control with no direct exposure today.
  **Low** is nuisance, self-inflicted-only, or exposure of something already public. A release gate
  should read "no open High".
- Keep every table in number order, not date order.

Current version: **0.3.0**.

## Feature requests, open: in progress or unbuilt

| # | Request | Requested | State |
|---|---------|-----------|-------|
| FR-1 | [Separate keys for reading and changing mail](#fr-1-separate-keys-for-reading-and-changing-mail) | 2026-12-24 | Not started; waits for a decision to let the app change mail |
| FR-2 | [Find real mail in Spam](#fr-2-find-real-mail-in-spam) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-3 | [Flag possible phishing](#fr-3-flag-possible-phishing) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-4 | [Open a message from the reading list](#fr-4-open-a-message-from-the-reading-list) | 2026-12-24 | Built; waits for a check that the addresses open the right message |

## Feature requests, closed: shipped, resolved or declined

Every Request link points into [closed/](closed/), where the section lives now.

| # | Request | Requested | Outcome | Closed | Version |
|---|---------|-----------|---------|--------|---------|

## Triage requests, open: reported, cause unknown

| # | Report | Reported | State |
|---|--------|----------|-------|

## Triage requests, closed: diagnosed

| # | Report | Reported | Outcome | Closed | Version |
|---|--------|----------|---------|--------|---------|

## Security findings, open: exposed or unmitigated

| # | Finding | Severity | Found | State |
|---|---------|----------|-------|-------|

## Security findings, closed: fixed, accepted or declined

| # | Finding | Severity | Found | Outcome | Closed | Version |
|---|---------|----------|-------|---------|--------|---------|
| S-1 | [A sender could widen a suggested rule](closed/s-1.md) | Medium | 2026-12-24 | Fixed | 2026-12-24 | 0.3.0 |
| S-2 | [Gmail details are saved unencrypted](closed/s-2.md) | Low | 2026-12-24 | Accepted | 2026-12-24 | n/a |

## FR-1: Separate keys for reading and changing mail

If the app ever changes mail, let it hold two Fastmail tokens: a read-only one for mail, contacts and masked addresses, and a second that can only edit mail. It could then see contacts and masked addresses without being able to change them.

- **Fastmail:** its [help page](https://www.fastmail.com/help/articles/5254602856719) lists read-only access as an option for a JMAP token, apparently covering the whole token. That would make two tokens necessary; confirm it on the token page.
- **The second token would still be powerful.** Fastmail's Email permission includes deleting mail for good, so the app needs its own short list of allowed changes, as `READ_METHODS` does for reading.
- **It could be optional.** Without it, the app stays read-only.
- **Gmail** grants mail and contacts permissions separately, so one sign-in may be enough.
- **Masked addresses** aren't read today. That is new work on its own.

## FR-2: Find real mail in Spam

Also scan the Spam folder and list messages that look genuine, so the person can rescue them. The app only points them out; moving them is done in Fastmail or Gmail.

**Built.** The rules are in the [README](../mail-tidy/README.md#how-it-decides). **Left to do:** see on a real account whether it finds real mail, and nothing else.

- **A matching address isn't proof.** From can be forged, and Spam is where forgeries land, so only a DMARC pass counts, and one sign from [FR-3](#fr-3-flag-possible-phishing) rules a message out.
- **A sensitive topic isn't evidence**, since scams are written to look like bills and account alerts.
- **Spam stays out of everything else** through its own mark on `Message`, so it can't change the reading list, delete groups, rules, counts or habits.
- **If it finds too little:** a real sender without a DMARC record never gets a pass. An aligned DKIM pass could be accepted too.

## FR-3: Flag possible phishing

Review messages for signs of phishing and list the suspicious ones with a plain reason for each. Use the SPF, DKIM and DMARC results first, then the links, and a private URLScan.io scan where those leave doubt. Skip the scan when a message is already obviously phishing.

**Built, all three steps.** The signs are in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** confirm the name each service uses in `Authentication-Results`, adjust the weights in `phishing.rs` after seeing real mail, and try URLScan with a real key.

The owner decided on 2026-12-24:

- Message text is downloaded only for suspicious messages.
- URLScan is only for messages still suspicious after that, whose links can't be verified another way.
- All mail that is read gets protection against instructions aimed at AI assistants.
- The person can say a message isn't phishing and have the scan removed.

Why it works as it does:

- **A pass isn't proof of safety, and a fail isn't proof of phishing.** A scammer's own domain can pass; forwarding and mailing lists can break a real message. So no single weak sign lists a message.
- **Only the site's address goes to URLScan.** Opening a full link can confirm the address is live, use up a one-time link, or unsubscribe or approve something, and it can contain a sign-in token. The cost is missing a bad page on an otherwise normal site.
- **Earlier scans are looked up first**, since that doesn't open the site.
- **A clean result never lowers suspicion.** Phishing pages can hide from scanners.
- **Removal is by request.** URLScan's [API](https://docs.urlscan.io/apis/urlscan-openapi) has no way to delete an ordinary scan, and its [FAQ](https://docs.urlscan.io/pages/faq) says to use the Report button on the scan's page, so the app opens that page. Live scans can be purged by an app, but they need a paid URLScan Pro account.

## FR-4: Open a message from the reading list

In "Read these", let the person scroll the list and click a message to open that email in Fastmail or Gmail, in their browser.

**Built** for every group in "Read these". **Left to do:** check that each address opens the right message in the right account. Neither service documents its format:

| Service | Address | Based on |
| --- | --- | --- |
| Fastmail | `https://app.fastmail.com/mail/Inbox/<thread id>.<message id>?u=<account id>` | The owner confirmed the shape in a browser. Unconfirmed: that `u` is the API's account id without its first letter, and that `Inbox` works for mail elsewhere |
| Gmail | `https://mail.google.com/mail/?authuser=<address>#all/<message id>`, or `#spam/` | Not confirmed. Gmail's own page shows `#inbox/` and a longer id made of letters, unlike the API's |

- **If Gmail doesn't accept the API's id**, the known alternative is a search for `rfc822msgid:`. It needs the Message-ID header, and puts text the sender wrote into a search.
- **It opens in the mail service, not in the app**, which would mean downloading and showing message text.
- **The Gmail address names the account**, because `/u/0/` is whichever account signed in first.
- **Opening usually marks the message as read**, because the mail service does that, so the message leaves the list at the next check.
