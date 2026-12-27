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
| FR-1 | [Separate keys for reading and changing mail](#fr-1-separate-keys-for-reading-and-changing-mail) | 2026-12-24 | Built; waits for a check with a real account |
| FR-2 | [Find real mail in Spam](#fr-2-find-real-mail-in-spam) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-3 | [Flag possible phishing](#fr-3-flag-possible-phishing) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-4 | [Open a message from the reading list](#fr-4-open-a-message-from-the-reading-list) | 2026-12-24 | Built; waits for a check that the addresses open the right message |
| FR-5 | [See several accounts at once](#fr-5-see-several-accounts-at-once) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-6 | [Connect Apple's iCloud Mail](#fr-6-connect-apples-icloud-mail) | 2026-12-24 | Not started; ready to build |
| FR-7 | [Settings panel](#fr-7-settings-panel) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-8 | [Mark a sender as known](#fr-8-mark-a-sender-as-known) | 2026-12-24 | Built; waits for a check with a real account |
| FR-9 | [List mail that looks like spam](#fr-9-list-mail-that-looks-like-spam) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-10 | [Check QR codes and known bad sites](#fr-10-check-qr-codes-and-known-bad-sites) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-11 | [Say that a message isn't a scam or spam](#fr-11-say-that-a-message-isnt-a-scam-or-spam) | 2026-12-24 | Built; waits for a check with a real account |
| FR-12 | [File a message into a chosen folder](#fr-12-file-a-message-into-a-chosen-folder) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-13 | [One screen for all real mail](#fr-13-one-screen-for-all-real-mail) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-14 | [Make more room for mail](#fr-14-make-more-room-for-mail) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-15 | [Let an AI model read listed mail](#fr-15-let-an-ai-model-read-listed-mail) | 2026-12-24 | Built; waits for a check in the app |
| FR-16 | [Let the AI use URLScan](#fr-16-let-the-ai-use-urlscan) | 2026-12-24 | Built; waits for a check with a real URLScan key |
| FR-17 | [Use the same setup on several devices](#fr-17-use-the-same-setup-on-several-devices) | 2026-12-25 | Built; waits for a check on a second computer |
| FR-18 | [Choose AI models by price and see what they cost](#fr-18-choose-ai-models-by-price-and-see-what-they-cost) | 2026-12-25 | Built; waits for a check against a real bill |
| FR-19 | [Keep people, alerts and services apart](#fr-19-keep-people-alerts-and-services-apart) | 2026-12-25 | Built; waits for a check with real accounts |
| FR-20 | [Move secrets out of contacts](#fr-20-move-secrets-out-of-contacts) | 2026-12-26 | Not started; ready to build the scan |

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
| TR-2 | [A real bank alert isn't listed](closed/tr-2.md) | 2026-12-24 | Fixed | 2026-12-25 | 0.3.0 |

## Security findings, open: exposed or unmitigated

| # | Finding | Severity | Found | State |
|---|---------|----------|-------|-------|

## Security findings, closed: fixed, accepted or declined

| # | Finding | Severity | Found | Outcome | Closed | Version |
|---|---------|----------|-------|---------|--------|---------|
| S-1 | [A sender could widen a suggested rule](closed/s-1.md) | Medium | 2026-12-24 | Fixed | 2026-12-24 | 0.3.0 |
| S-2 | [Gmail details are saved unencrypted](closed/s-2.md) | Low | 2026-12-24 | Accepted | 2026-12-24 | n/a |
| S-3 | [The sign-in for changes allows more than the app does](closed/s-3.md) | Medium | 2026-12-24 | Accepted | 2026-12-24 | 0.3.0 |
| S-4 | [A setup file can hold sign-ins](closed/s-4.md) | Medium | 2026-12-25 | Accepted | 2026-12-25 | 0.3.0 |

## FR-1: Separate keys for reading and changing mail

Hold two sign-ins for an account: a read-only one for mail and contacts, and a second that is used only to change mail.

**Built** with [FR-12](#fr-12-file-a-message-into-a-chosen-folder), for Fastmail and Gmail. The guards are in [SECURITY.md](SECURITY.md#what-is-protected), and the owner accepted what the second sign-in could do in [S-3](closed/s-3.md). **Left to do:** confirm on Fastmail's token page that a token can include Email without being read-only, and leave everything else out.

- **It is optional.** Without it, the app only reads.
- **Gmail** gets a second sign-in too, instead of a wider first one, so that the code that reads mail never holds a token that can change it.
- **Masked addresses** were part of the first idea: the reading token could see them without being able to change them. They aren't read today. That is new work on its own.

## FR-2: Find real mail in Spam

Also scan the Spam folder and list messages that look genuine, so the person can rescue them. The app only points them out; moving them is done in Fastmail or Gmail.

**Built.** The rules are in the [README](../mail-tidy/README.md#how-it-decides). **Left to do:** see on a real account whether it finds real mail, and nothing else.

- **A matching address isn't proof.** From can be forged, and Spam is where forgeries land, so only a passed sender check counts, and one sign from [FR-3](#fr-3-flag-possible-phishing) rules a message out.
- **A sensitive topic isn't evidence**, since scams are written to look like bills and account alerts. It only narrows: list mail from a sender the person doesn't know needs one on top of the evidence, because on a real account nearly everything listed was genuine advertising.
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
- **The list of company names only raises suspicion.** A domain missing from an entry makes real mail look like a scam, and one the company has let go lets a scam through. So each comes from the company's own pages or [Sublime Security's open rules](https://github.com/sublime-security/sublime-rules), and its DNS records were checked too. An official page isn't enough by itself: Norton's list still names `securenorton.com`, which was parked and took no mail on 2026-12-24. Mail that uses such a domain is flagged (`ABANDONED`). Confirm a missing one with two public DNS servers, because a home network's filter can hide a working domain.
- **To test a change to that list**, run the check on every domain in Sublime's rules and look at what it flags. That is how Apple's hidden-address relay was found to be flagged by mistake.
- **Not covered yet:** phone companies, health insurers, pharmacies, airlines, toll services, state agencies and several shops, because no reliable list of their sending domains was found.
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

**Built.** What it does is in the [README](../mail-tidy/README.md#several-accounts-and-settings), what is saved in [SECURITY.md](SECURITY.md#unguarded-and-why). **Left to do:** carry over a real sign-in, use two real accounts, and disconnect one.

The owner decided on 2026-12-24:

- **Mail details may be saved on this computer, for every account.** Local storage isn't treated as a trust boundary: Thunderbird, Outlook and Apple's Mail app also keep mail there, mostly unencrypted. This goes further than [S-2](closed/s-2.md), which covered only Gmail's details.
- **The accounts share one combined list**, with the account shown on each message.
- **Known people are shared**: contacts, people written to and marked senders.

Why it works as it does:

- **Everything drawn from an account's own mail stays with it**: deleting habits, delete groups, rules, history with a company, and who is a new sender. Rules are made inside each service.
- **Each account's file holds only its own people.** They are combined when shown, so disconnecting one account leaves nothing of it in another.
- **Mail in Spam counts as real only once its text was read.** Sharing people can make a sender known after the last check, when their mail in Spam hadn't been looked at.
- **Results from older scam rules aren't shown.** `FINDINGS_VERSION` in `phishing.rs` decides, so raise it when what is kept from a text changes.
- **One thing at a time.** Checking, connecting and disconnecting change the same files, so a second one is refused. A long first Gmail check therefore blocks adding an account.
- **Fastmail's texts are downloaded again at every check.** Reusing the saved findings would avoid it.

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

Sign-ins and saved details are already kept for each account ([FR-5](#fr-5-see-several-accounts-at-once)), so iCloud needs a new `Provider`, not new storage.

## FR-7: Settings panel

One place to manage accounts, API keys, light or dark mode, and the app's other choices.

**Built.** The settings are in the [README](../mail-tidy/README.md#several-accounts-and-settings). **Left to do:** use each one in the app with a real account, and add, replace and remove a real URLScan key.

- **Keys and tokens are never shown.** The window can save or remove one but not read it back ([SECURITY.md](SECURITY.md#what-is-protected)), so the panel only says "Saved" or "Not added".
- **No switch for a protection.** Read-only access, asking before each URLScan check and the scam rules are not settings.
- **A new limit applies at the next check**, because a scan can take hours and shouldn't start just because a menu changed.
- **Dark mode has its own colors**, in one block in `style.css`. Text has a contrast of at least 4.5 to 1 on its background, and the words beside red, yellow and green stay. Check both when adding a color.
- **The window stays hidden until its page has loaded** (`main.rs`), because an empty window is white and flashed before a dark page. `theme.js` runs before the stylesheet for the same reason.
- **It is a dialog in the main window.** A second window would need its own permissions.
- **The dialog's width doesn't follow the text size**, or the slider would move under the pointer while it is dragged.

## FR-8: Mark a sender as known

Let the person mark a sender under "Look at these carefully" as known, and warn them if mail from a marked sender could be an impersonation. Requested while settling [TR-1](closed/tr-1.md).

**Built.** What a mark does is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** mark and remove a real sender.

- **A mark covers one address, not a domain.** An organization with many addresses needs a mark for each. A whole domain would be a wider promise, and at a personal mail provider it would cover strangers.
- **The warning is only for marked senders.** The owner asked for it there. Some real mail has no recorded check, so warning about contacts and people written to could flag genuine mail.
- **It uses the result the mail service recorded**, not a lookup of the domain's DMARC policy. A pass counts even where the policy is "none", because a forgery of that address would fail.
- **No "Mark as known" under "Possible scams"**, where a wrong press costs the most. [FR-11](#fr-11-say-that-a-message-isnt-a-scam-or-spam) has a safer button there.
- **Marks count in every account**, by the owner's choice with [FR-5](#fr-5-see-several-accounts-at-once). There is one list, and disconnecting the last account deletes it.

## FR-9: List mail that looks like spam

Point out ordinary spam that reached the inbox: unwanted bulk mail that isn't a scam. Before this, a sender showed up under "Could go" only after several messages.

**Built.** The rules are in the [README](../mail-tidy/README.md#how-it-decides), and `likely_spam` in `analyze.rs` applies them. **Left to do:** see on a real account that it lists no wanted mail.

- **Fixed rules, by the owner's choice (2026-12-24).** A word model trained on Trash was declined: it needs a full Trash, gives vaguer reasons, and people also trash real mail such as old receipts.
- **Yellow, not red**, so that red keeps meaning danger.
- **If it lists wanted newsletters**, look first at "The first mail from this sender came in the last month". It is true of everything newly subscribed to.

## FR-10: Check QR codes and known bad sites

Two ways to catch scams that the other signs miss: read the QR codes in pictures, and compare links with public lists of scam sites.

**Built, both.** What they do is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md#untrusted-data). **Left to do:** run the live check on both services and see whether either list or the QR code sign flags real mail, that Phishing.Database can be downloaded day after day, and that a picture from a real Fastmail message can be downloaded. Its address comes from an example of Fastmail's answer that someone else published.

The owner decided on 2026-12-25:

- **Pictures are downloaded only from recent unread mail from strangers.** Waiting for another sign would miss the scams that are nothing but a picture. Pictures on the web stay unloaded.
- **Both CERT Polska's list and Phishing.Database are used**, and a match only in the second counts for less.

Why it works as it does:

- **The lists were counted on 2026-12-25.** CERT Polska's had about 130,000 sites, of which only about 2,000 end in `.pl`, so it is of use outside Poland. Phishing.Database had about 390,000, and named all of `sites.google.com`. That is why sites that anyone can have a page on are never compared.
- **A list is downloaded once a day, and a failed download isn't tried again for 12 hours.** Phishing.Database's host began to refuse the owner's address (error 403) on 2026-12-25, after a few downloads within hours while this was built. Whether one a day is always accepted isn't known. The app works without the list, and Alerts says so.
- **A QR code alone is a weaker sign**, since tickets and parcel returns have them too.
- **Mail is compared once, when it is checked**, and the result is saved with it. The lists are 14 MB, too much to search each time the window is drawn.
- **A picture with many corner marks is refused before it is decoded.** `rqrr` has no limit of its own, so `corner_marks` counts them with the same test it uses. Check that they still agree when updating it.
- **`qr_sites` has a default value when read back**, because a Gmail cache from before it existed would otherwise be thrown away whole, with every header in it.

**Declined:** [Google Safe Browsing](https://developers.google.com/safe-browsing/v4/usage-limits) is for non-commercial use only, needs a Google key and has rules for how a warning is worded. URLhaus needs a key for every person. The OpenPhish feed is small and lists whole shared hosts.

## FR-11: Say that a message isn't a scam or spam

Give the person buttons to correct the app: "Not a scam" under "Possible scams" and "Not spam" under "Looks like spam".

**Built.** What each one does is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** press both on real mail, and undo them.

- **"Not a scam" trusts less than "Mark as known".** Requests for money, password boxes and programs still count, because the sender's account could be broken into later.
- **The sender is covered only if confirmed.** Otherwise one press on a forged message would clear the address it poses as.
- **Marks aren't sent anywhere**, so Fastmail and Gmail don't learn from them.
- **Marks take effect at once**, "Mark as known" included, because the lists are drawn again from the saved results.

## FR-12: File a message into a chosen folder

Let the person file a message from the app's lists with one button or a couple of clicks, into folders they set up beforehand. It must suit nested folders such as Topic > Year > Month without a trip to Settings each month.

**Built**, together with Mark as read. What it does is in the [README](../mail-tidy/README.md#file-and-mark-mail), the guards in [SECURITY.md](SECURITY.md). **Left to do:** the filing checks in [TESTING.md](TESTING.md#by-hand), on both services.

The owner decided on 2026-12-24:

- **The app may change mail**, for each account where the person allows it.
- **Filing leaves the message unread.**
- **Where changes are allowed, Done becomes Mark as read** and does that in the mail service. Messages marked Done earlier aren't changed, because they were cleared on the promise that nothing happens to them there.

Why it works as it does:

- **Where changes aren't allowed, the button still says Done**, because Mark as read would be untrue.
- **Missing year and month folders are made without asking.** Asking would add a click at the start of every month. The folder a person chose is never made again if it is gone.
- **`Email/set` and `Mailbox/set` can also delete**, so allowing them by name wouldn't be enough. `Change` describes the few allowed changes instead.
- **A message is checked before any folder is made**, so a refusal leaves nothing behind.
- **Only a message in the inbox or archive is moved.** For one already in a folder, it isn't clear whether to move it or to add a second folder.
- **Marking as read isn't opening.** Three opened messages give a company a history, which softens the scam rules, so mail cleared in the app is left out of that.
- **Changes are sent one at a time, in order**, over one connection for each account, so that several quick ones can't overtake each other.
- **Gmail has labels, not folders.** A label is inside another when its name starts with the other's and a slash.

**Not part of this:** deleting mail, filing many messages at once, rules that file by themselves, and moving mail out of Spam. Each would be its own request.

## FR-13: One screen for all real mail

Show all the real mail on one screen, with a summary, and let the person act on messages so that the next ones come up.

**Built** as "Read these". What it does is in the [README](../mail-tidy/README.md#review-your-mail), the guards in [SECURITY.md](SECURITY.md). **Left to do:** clear a real list with it.

The owner decided on 2026-12-24:

- **Done and Later clear only the app's list.** Where the app may change mail, [Mark as read](#fr-12-file-a-message-into-a-chosen-folder) takes the place of Done.
- **"Not sure" mail is included**, after mail that looks real, because bills and appointments from unknown senders land there. Possible scams and likely spam are not.
- **A list with the chosen message beside it**, and a summary of everything to review.

Why it works as it does:

- **The summary at the top is counts, not a digest.** It uses the same phrases that protect bills and appointments, and only in subjects for list mail, so it works without [an AI model](#fr-15-let-an-ai-model-read-listed-mail).
- **Every message has its own line.** Folding a sender's messages together would let Done clear mail the person hadn't seen.
- **Cleared mail is taken out before the list is cut to length**, or it would keep using up places.
- **After Done, the keyboard is on the next message, not its Done button**, so pressing Enter twice doesn't clear one unseen.
- **Possible scams have their own page**, so that nothing doubtful sits among real mail.

## FR-14: Make more room for mail

Use more of the window for mail: no bar across the top, alerts on their own page, content that fits the window, and a choice of text size.

**Built.** What it does is in the [README](../mail-tidy/README.md#find-your-way-around). **Left to do:** the layout checks in [TESTING.md](TESTING.md#by-hand), with real accounts.

The owner decided on 2026-12-24:

- **The bar stays on the left**, in small windows too, with the accounts, Check mail again and Settings at its bottom. The logo is at the top right without a bar.
- **Every alert is on the Alerts page**, a failed check included. Only the number in the left bar shows it elsewhere, so it turns red.
- **A small window doesn't shrink the text until nothing else helps.** Then it shrinks, but never below 14px.

Why it works as it does:

- **Every text size is in `rem`**, so the slider and the shrinking each change one number, at the top of `style.css`.
- **The two panes depend on a container query, not the window's width**, so that large text puts the message under the list as well.
- **The logo scrolls away with the page.** Held in place, it would cover mail or need a bar again.
- **Under the list, the message's buttons aren't held in view**, because they would cover a short window's view of the message.

## FR-15: Let an AI model read listed mail

Have an AI model help sort the mail under "Read these", run in one of three ways: a model file the app runs itself, the person's own server, or a remote service. Compare models to find the cheapest reliable one.

The owner decided on 2026-12-24:

- **What it does:** a one-line summary, a category and importance, a suggested folder, and a second look for scams.
- **It reads the full text and headers**, with a remote service too. Headers can also be shown to the person.
- **llama.cpp's server ships in the app**, so that choosing a model file is enough.
- **Benchmark on invented mail**, with local models, Fireworks, and Claude for comparison. The owner's own mail may be used too, but only with local models and Fireworks, and only counts from it are written down.

Limits that keep it a helper:

- **The fixed rules still decide** what is a possible scam, what may be deleted and what is protected. The model has no tools.
- **It can add a caution, never remove one.** Possible scams and likely spam are never sent to it.
- **Mail with instructions for an AI is always flagged**, even from a real or known sender, because it shows that the sender can't be trusted. The rules and the model each look for it, and the app then drops the rest of the model's answer.
- **It is told what the app knows about the sender** (`Evidence` in `lib.rs`): the sender check, how the person knows them, whose domain it is, earlier mail and where answers go. Without that, a model can only judge wording, and so can a test.

**Built**, with a [recommended model](AI_BENCHMARK.md#what-the-results-say) for each way of running it. **Left to do:** try AI setup in the real app, once with each of the three choices.

**Declined for now: Perplexity.** The reason to add it was that people may already pay for it, but [a subscription doesn't include API use](https://docs.perplexity.ai/docs/getting-started/projects): that takes a separate account with prepaid credits, so it saves no setup. It offers GLM 5.3 Flash and Claude at the same prices as their other services, says not to assume that requests aren't kept without a written agreement, and needs code of its own (`/v1/agent`).

## FR-16: Let the AI use URLScan

Give the AI model URLScan's results, and let it decide whether a scan would help it judge a message. The owner asked for this on 2026-12-24.

**Built.** After reading a doubtful message, the model may pick one of the sites it links to (`ai/sites.rs`), and the app looks for a recent scan. If the site is malicious, the person gets a warning and the model reads the message again knowing that. If there is no scan, the message says that a check would help. Results are saved (`site_checks.rs`), including those of checks the person starts. **Left to do:** try it with a real URLScan key.

**The owner decided on 2026-12-25:** earlier scans may be looked up without asking, and a new scan always needs the person's yes. A new scan opens the site, and a sender can give every recipient a different site name, so a visit can tell them that the address is in use.

Why it works as it does:

- **It is a second question**, so the first one and its [benchmark](AI_BENCHMARK.md) are unchanged. It is asked if the rules or the model have a doubt, or if the sender is new.
- **The model picks a number, never an address**, so a message can't make it send anything else.
- **A clean result changes nothing**, and the model isn't told of it. Scam pages can hide from scanners, so it could only lower suspicion wrongly.
- **Mail that instructs an AI gets no lookup.**
- **A caution from the AI also offers the person a check** of the message's sites. The rules alone offered one only where they had doubts of their own.

## FR-17: Use the same setup on several devices

Bring accounts, marks and settings to another computer without doing it all again.

**Built** as a file that the person saves on one computer and opens on the other. What it holds is in the [README](../mail-tidy/README.md#use-the-same-setup-on-another-computer), the guards in [SECURITY.md](SECURITY.md#untrusted-data). **Left to do:** move a real setup to a second computer, once with sign-ins and once without.

The owner decided on 2026-12-25:

- **A file, and no sync.** Sync through a shared folder would also have to carry over what was taken back, such as a removed mark, and settle which computer is right.
- **Sign-ins and keys are optional**, off by default, and the file is always encrypted. What that risks is in [S-4](closed/s-4.md).

Why it works as it does:

- **Opening a file only adds**, so it can be done twice or on a computer already in use. The cost is that a mark removed on one computer comes back when an older file is opened there.
- **Marks and cleared messages fit on any computer**, because accounts and messages are named by ids that come from the mail service.
- **A model file and the person's own AI server are left out.** Another computer may not have or reach them.
- **The password's cost is a constant in `setup.rs`.** The library's own suggested values may change with an update, and older files would no longer open.

## FR-18: Choose AI models by price and see what they cost

Make the list of AI models easier to choose from, show what each one costs, and keep track of what AI reading has used. The owner asked for this on 2026-12-25, with the list updating itself whenever the app fetches models.

**Built.** What it does is in the [README](../mail-tidy/README.md#let-an-ai-model-help), the estimate in [AI_BENCHMARK.md](AI_BENCHMARK.md#the-estimate-in-the-app), and the guards in [SECURITY.md](SECURITY.md#untrusted-data). **Left to do:** compare a day of real use with the bill from Fireworks.

The owner decided on 2026-12-25:

- **No monthly limit for now.** One could stop AI reading once the saved totals reach it, but not for a model without a known price.
- **Usage stays when AI reading is turned off**, so that the month's total stays right. It goes with the last account, and a setup file leaves it out.

Why it works as it does:

- **Prices come from [models.dev](https://models.dev)**, a public list under the MIT license that needs no key. Neither Fireworks nor Claude gives prices in its own list of models. On 2026-12-25 its prices for GLM 5.3 Flash and DeepSeek V4.1 Flash matched [Fireworks' price page](https://docs.fireworks.ai/serverless/pricing), and its ids matched almost every model of both services.
- **The app ships with no price list**, because it would go out of date. Prices are fetched with the models, and before AI reading if they are over a week old. Otherwise someone who keeps the model the app fills in would never get any.
- **Dollars are worked out when the mail is read**, so that a later price change doesn't rewrite the past.
- **Every answer is counted, not every message** (`Model::ask` in `ai/run.rs`). A message can take three, and one that is cut off or unusable is charged for too.
- **A price that isn't known is never shown as $0.**
- **A model that did badly in the benchmark has no mark**, so it can be high in the list because it is cheap.

**Declined: asking the services what was spent.** Claude's [usage and cost API](https://platform.claude.com/docs/en/build-with-claude/usage-cost-api) needs an Admin key, which an individual account can't create without setting up an organization. Such a key also allows far more than reading mail needs.

## FR-19: Keep people, alerts and services apart

Sort real mail into finer groups, such as contacts and services the person uses, so that company notices don't crowd out mail from family. Alerts that need action, such as an unexpected login, a critical vulnerability or a locked card, go between people and services.

**Built.** What goes where is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** see on real accounts that companies and people land in the right groups, and that "Act soon" stays short.

The owner decided on 2026-12-25:

- **Contacts are apart from others the person knows**, and services are taken out of both and out of "Not sure".
- **Services have a neutral color.** The person never vouched for them, so they aren't shown as looking real.
- **Critical alerts have their own group** between people and services.
- **What the AI says needs the person goes right below their contacts**, from every other group.

Why it works as it does:

- **Services come last.** Before "Not sure", they would push down mail from a person the app doesn't know yet.
- **For contacts and people written to, only a role address makes a service.** How often someone writes, or that they write through a mailing list, says nothing about whether they are a person. A company in the contacts with an unusual address therefore stays among people, unless it only sends list mail that the person usually deletes and never answered: what the person does with the mail does say something. To fix another, add its role word to `OFFICE_ROLES` in `automated.rs`, never its name.
- **`OFFICE_ROLES` is apart from `ROLES`**, because `ROLES` also decides what may be suggested for deletion.
- **An alert's wording earns it nothing.** Scammers write exactly these alerts, so the sender decides whether one goes under "Act soon". A known company's alert that isn't confirmed goes under "Not sure", not to the bottom with services.
- **"Needs you" changes a message's place and nothing else**, because the AI can be talked into it. A message from a stranger stays yellow there, and one with an AI caution or a malicious site isn't moved. It is done in the window, so the lists that the rules make stay as they are.
- **Listed companies count without a history**, because many people never open such alerts, and because sites where anyone can have a page, such as `google.com`, can't build one.
- **Only critical mail is newly listed.** More statements and delivery updates stay [declined](closed/tr-2.md). A grid of 72,576 invented messages, compared before and after, showed no other difference and none in what counts as a possible scam.

## FR-20: Move secrets out of contacts

Find contacts that hold passwords, Social Security numbers or other secrets, copy those to 1Password, and then remove them from the contact.

The owner decided on 2026-12-26 that the app may remove a secret from a contact, but only when both are true:

1. **The app has verified the record in 1Password.** It reads the saved item back and compares it with what the contact holds.
2. **The person has ticked a box** saying they confirmed that it is there.

**Build it in three steps**, each useful without the next:

1. **Scan.** Request notes, custom fields, names and phone numbers besides email addresses, in `Client` in `jmap.rs` and `contacts` in `gmail.rs`. The sign-ins for reading should already allow this. Then see how many false alarms real contacts give.
2. **Copy to 1Password**, with its command-line tool `op`. The person reviews each find, picks a vault and presses a button. Its [SDKs](https://developer.1password.com/docs/sdks/desktop-app-integrations) that sign in through the desktop app are for Go, JavaScript and Python, and the core is Rust.
3. **Remove from the contact**, under the two conditions above.

**What to look for:** Social Security and card numbers, and values labeled as a password, PIN, passport or account number. That includes a contact made only to hold one, such as "Bank PIN" with the PIN as its phone number. Birthdays, home addresses and ordinary phone numbers aren't flagged. A password without a label will sometimes be missed.

**Traps:**

- **The scan must not create a new copy of the secret.** Keep it in memory only: never in `mailbox-<id>.json`, a log, a setup file or an AI request. The window gets the contact's name, the kind of secret and a masked value.
- **Never pass a secret as a command argument**, where other programs can see it. `op` can [create an item from standard input](https://www.1password.dev/cli/reference/management-commands/item). Test that first, since [an older version failed at it](https://1password.community/discussion/130246/1password-cli-2-error-creating-with-json).
- **The box starts unticked, and counts for one record**, not for a whole list. If the read-back fails or differs, it can't be ticked.
- **Read the contact again right before changing it**, and stop if it changed since the scan. Remove only the text that was found, and leave the rest of the contact as it was.
- **Removing can't be undone from the app**, because it keeps no copy. The one in 1Password is what is left, which is why both conditions matter.
- **Copies can remain** on synced phones and in backups. Say so, and suggest changing an exposed password.
- **Without 1Password or `op`, the scan still works** and says what it found.

**To settle before step 3:**

- **The sign-in.** The app can't change contacts today: `Changer` covers mail only, and Google's sign-in for changes asks only for `gmail.modify`. Check what each service offers, keep it optional and apart from the sign-in for reading, and file what it allows beyond this as a security finding, as [S-3](closed/s-3.md) did for mail.
- **A contact made only to hold a secret.** Removing the secret leaves a nearly empty contact. Whether the app may delete it is for the owner to decide. Until then it doesn't.

When step 3 ships, update what the app may change in [SECURITY.md](SECURITY.md#what-is-protected), the [README](../mail-tidy/README.md#things-that-must-stay-true) and `CLAUDE.md`.
