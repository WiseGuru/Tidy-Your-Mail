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
| FR-5 | [See several accounts at once](#fr-5-see-several-accounts-at-once) | 2026-12-24 | Not started; ready to build |
| FR-6 | [Connect Apple's iCloud Mail](#fr-6-connect-apples-icloud-mail) | 2026-12-24 | Not started; ready to build, after FR-5 |
| FR-7 | [Settings panel](#fr-7-settings-panel) | 2026-12-24 | Not started; ready to build, with the account list following FR-5 |
| FR-8 | [Mark a sender as known](#fr-8-mark-a-sender-as-known) | 2026-12-24 | Built; waits for a check with a real account |
| FR-9 | [List mail that looks like spam](#fr-9-list-mail-that-looks-like-spam) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-10 | [Check QR codes and known bad sites](#fr-10-check-qr-codes-and-known-bad-sites) | 2026-12-24 | Not started; needs a decision on each source |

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
| TR-1 | [Real mail from known organizations is listed as doubtful](closed/tr-1.md) | 2026-12-24 | Fixed | 2026-12-24 | 0.3.0 |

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

- **A matching address isn't proof.** From can be forged, and Spam is where forgeries land, so only a passed sender check counts, and one sign from [FR-3](#fr-3-flag-possible-phishing) rules a message out.
- **A sensitive topic isn't evidence**, since scams are written to look like bills and account alerts.
- **Spam stays out of everything else** through its own mark on `Message`, so it can't change the reading list, delete groups, rules, counts or habits.
- **A sender without a DMARC record can still pass**, if the message carries a valid signature from the domain in its From address. That is the same proof.

## FR-3: Flag possible phishing

Review messages for signs of phishing and list the suspicious ones with a plain reason for each. Use the SPF, DKIM and DMARC results first, then the links, and a private URLScan.io scan where those leave doubt. Skip the scan when a message is already obviously phishing.

**Built, all three steps.** The signs are in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** run the live check on both services, adjust the weights in `phishing.rs` after seeing real mail, and try URLScan with a real key. The weights are estimates until then.

The owner decided on 2026-12-24:

- Message text may be downloaded for any message where that helps detection. The app reads recent unread mail and mail in Spam that could be real.
- URLScan is only for messages still suspicious after that, whose links can't be verified another way.
- All mail that is read gets protection against instructions aimed at AI assistants.
- The person can say a message isn't phishing and have the scan removed.

Why it works as it does:

- **A pass isn't proof of safety, and a fail isn't proof of phishing.** A scammer's own domain can pass; forwarding and mailing lists can break a real message. So no single weak sign lists a message.
- **Fastmail spreads its results over four headers**, with DMARC in the last ([sample](https://github.com/shotacure/MailAuthInfoViewer/issues/14)). Reading only the topmost finds none of them. This comes from other people's messages and isn't confirmed on this app's accounts.
- **The list of company names only raises suspicion**, and holds only companies whose own pages or several others say where their mail comes from. A domain missing from an entry makes real mail look like a scam.
- **No mail libraries, raw messages or provider spam scores.** Both services already return a message's parts and their own check. Raw mail would bring every attachment with it, and repeating the check here would tell DNS servers who writes to the person.
- **Hidden text alone is no sign**, because ordinary newsletters hide their preview line.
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
| Gmail | `https://mail.google.com/mail/?authuser=<address>#all/<message id>`, or `#spam/` | The owner confirmed it opens the right message. Unconfirmed: `#spam/` |

- **If Gmail stops accepting the API's id**, the known alternative is a search for `rfc822msgid:`. It needs the Message-ID header, and puts text the sender wrote into a search.
- **It opens in the mail service, not in the app**, which would mean downloading and showing message text.
- **The Gmail address names the account**, because `/u/0/` is whichever account signed in first.
- **Opening usually marks the message as read**, because the mail service does that, so the message leaves the list at the next check.

## FR-5: See several accounts at once

Let the person connect more than one account, keep what was read from each, and see them all in one window without disconnecting or reading everything again.

**What allows only one account today:**

- **Sign-ins.** `accounts.rs` has one keyring entry per service, and `save` removes the other service's. Each account needs its own entry, and the sign-in already saved must carry over.
- **Saved Gmail details.** There is one `gmail-cache.json`, and a second address replaces the first one's. Each account needs its own file.
- **The report.** `Report` and the window's wording name one account and one service. Each item has to say which account it came from.
- **Opening a message.** `Listed` in `main.rs` finds a message by its id alone. Ids are only unique within an account, so it needs the account too, or a click could open or check the wrong message.
- **Disconnect** removes every sign-in, the Gmail file and the URLScan key. It has to work on one account, and keep the URLScan key while another account is connected.

The owner decided on 2026-12-24:

- **Mail details may be saved on this computer, for every account.** Local storage isn't treated as a trust boundary: Thunderbird, Outlook and Apple's Mail app also keep mail there, mostly unencrypted. This goes further than [S-2](closed/s-2.md), which covered only Gmail's details. Only Gmail's message details and who the person has written to are saved now, so showing an account before it is checked again also needs its last results, and Fastmail needs a file of its own. Message text isn't needed for this and stays unsaved.
- **The accounts share one combined list**, with the account shown on each message.

Suggested, unless building it shows otherwise:

- **Keep delete groups and rules apart by account**, because rules are made inside each service.
- **Share known people, but not deleting habits.** Someone the person writes to from one account would count as known in the others, which may mean fewer real messages called doubtful.

**Watch for:**

- **Old results must look old.** Show when each account was last checked. A saved message may since have been read, moved or deleted.
- **One account failing must not hide the others.** An expired Google sign-in should be reported beside that account only.

## FR-6: Connect Apple's iCloud Mail

Let the person connect an iCloud Mail account (icloud.com, me.com or mac.com), as they can Fastmail or Gmail.

This is Apple's mail service, not the Mail app on a Mac (confirmed by the owner, 2026-12-24). Reading the app's files would work only on a Mac, only with Full Disk Access, and in a format Apple doesn't document.

**Signing in.** The app would read over IMAP, at `imap.mail.me.com` port 993 ([Apple's settings](https://support.apple.com/en-us/102525)). There are two ways in:

| Way in | What is known |
| --- | --- |
| App-specific password | Works for any mail app, and needs two-factor sign-in on the Apple Account. [Apple's page](https://support.apple.com/en-us/102654) offers no read-only or mail-only choice, and the same password also sends mail |
| Approving the app with the Apple Account | [Apple's page](https://support.apple.com/en-us/121539) limits it to "supported" apps and doesn't say how an app becomes one, or whether access can be read-only. A [developer forum thread](https://developer.apple.com/forums/thread/825772) points to a form for expressing interest |

**Use the app-specific password.** The owner accepted on 2026-12-24 that it can't be made read-only. Only the app's own code would keep it from changing mail, while Fastmail and Gmail each have a second lock on their side. In the change that builds this, file it as an `Accepted` security finding with the guards below as the mitigation, update [SECURITY.md](SECURITY.md), and tell the person when they connect.

**What it needs:**

- **Allow only reading commands**, as `READ_METHODS` does for Fastmail. Open folders with `EXAMINE`, which is read-only, and fetch with `BODY.PEEK`, which doesn't mark mail as read. Never contact the sending server.
- **Text sent to the server** needs a guard, because folder names and search words go into IMAP commands.
- **Contacts** aren't part of IMAP. They would need CardDAV, which is separate work. Without them, only people the person has written to count as known.
- **The sender check.** `read_auth` needs the name iCloud puts in `Authentication-Results`. It isn't confirmed, so read it from a real message. Until it is known, no message can pass, and "Found in Spam" stays empty.
- **Opening a message.** No address that opens one message on icloud.com was found. On a Mac, `message:` links open the Mail app, but they use the Message-ID, which the sender writes.
- **Message ids.** IMAP numbers belong to one folder and can be reset by the server, so saved details need the folder, its `UIDVALIDITY` and the number together.
- **Rules.** Check what iCloud's own mail rules can do before suggesting any.

[FR-5](#fr-5-see-several-accounts-at-once) isn't required, but doing it first avoids changing how sign-ins are stored twice.

## FR-7: Settings panel

One place to manage accounts, API keys, light or dark mode, and the app's other choices. Today they are spread over the header, the connect window and the URLScan question, and some can't be changed once set.

| Setting | Today | In the panel |
| --- | --- | --- |
| Accounts | Connect and Disconnect in the header, for one account | List each account with its service and last check. Add one, sign in again, or disconnect just that one. The list needs [FR-5](#fr-5-see-several-accounts-at-once) |
| URLScan key | Asked for at the first site check. Replacing or removing it means disconnecting everything | Show whether a key is saved, and add, replace or remove it |
| Appearance | Light only | Match the computer, Light or Dark |
| How much mail to read | Chosen only while connecting | Change it at any time, with the same time estimates for Gmail. Per account once FR-5 is built |
| Saved Trash and Keep marks | Cleared by Disconnect | Clear them without disconnecting |

**Order:** appearance, the URLScan key and how much mail to read don't depend on FR-5, so they can come first. The account list follows it.

**Watch for:**

- **Keys and tokens are never shown.** The window can save or remove one but not read it back ([SECURITY.md](SECURITY.md#what-is-protected)). The panel says "Saved" or "Not added", with no part of the key. Removing only the URLScan key needs a new command in `main.rs`; checking and saving already have one.
- **Dark mode needs its own colors.** `style.css` sets `color-scheme: light` and one set of colors, and some rules, such as the header and input boxes, use fixed colors outside that set. The red, yellow and green tones carry meaning, so check the contrast of each on its dark background, and keep the words beside them.
- **Apply the saved appearance before the page is drawn**, or a dark window flashes white when it opens. The content policy blocks inline scripts, so this belongs in a script file.
- **Reading less mail drops saved Gmail details.** Each scan forgets messages outside the limit, so raising it again downloads them again. Say so beside the setting.
- **A new limit applies at the next check.** Don't start a scan that can take hours just because a menu changed.
- **Use a dialog in the main window**, like the ones it already has. A second window would need its own permissions.
- **No switch for a protection.** Read-only access, asking before each URLScan check and the scam rules are not settings.

## FR-8: Mark a sender as known

Let the person mark a sender under "Look at these carefully" as known, and warn them if mail from a marked sender could be an impersonation. Requested while settling [TR-1](closed/tr-1.md).

**Built.** What a mark does is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** mark and remove a real sender.

- **A mark covers one address, not a domain.** An organization with many addresses needs a mark for each. A whole domain would be a wider promise, and at a personal mail provider it would cover strangers.
- **The warning is only for marked senders.** The owner asked for it there. Some real mail has no recorded check, so warning about contacts and people written to could flag genuine mail.
- **It uses the result the mail service recorded**, not a lookup of the domain's DMARC policy. A pass counts even where the policy is "none", because a forgery of that address would fail.
- **No button under "Possible scams"**, where a wrong press costs the most.
- **With [FR-5](#fr-5-see-several-accounts-at-once)**, decide whether marks are shared between accounts. There is one list today, and Disconnect deletes it.

## FR-9: List mail that looks like spam

Point out ordinary spam that reached the inbox: unwanted bulk mail that isn't a scam. Before this, a sender showed up under "Could go" only after several messages.

**Built.** The rules are in the [README](../mail-tidy/README.md#how-it-decides), and `likely_spam` in `analyze.rs` applies them. **Left to do:** see on a real account that it lists no wanted mail.

- **Fixed rules, by the owner's choice (2026-12-24).** A word model trained on Trash was declined: it needs a full Trash, gives vaguer reasons, and people also trash real mail such as old receipts.
- **Yellow, not red**, so that red keeps meaning danger.
- **If it lists wanted newsletters**, look first at "The first mail from this sender came in the last month". It is true of everything newly subscribed to.

## FR-10: Check QR codes and known bad sites

Two ways to catch scams the current signs miss. Neither is started.

| Idea | What it takes | What to decide |
| --- | --- | --- |
| Read QR codes in pictures | Downloading pictures from doubtful mail, and an image decoder that handles hostile files | Whether the extra risk and download are worth it |
| Compare links with a downloaded list of bad sites | A source that allows it, and a download that says nothing about the person's mail | Which source |

What is known about the sources:

- **[CERT Polska's list](https://cert.pl/en/warning-list/)** is free for any use and needs no key as far as its page says, but covers sites aimed at people in Poland.
- **[Google Safe Browsing](https://developers.google.com/safe-browsing/v4/usage-limits)** is for non-commercial use only, needs a Google API key, and has rules for how a warning is worded.
