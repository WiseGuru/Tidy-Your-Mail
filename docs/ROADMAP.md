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
| FR-6 | [Connect Apple's iCloud Mail](#fr-6-connect-apples-icloud-mail) | 2026-12-24 | Built; waits for a check with a real account |
| FR-9 | [List mail that looks like spam](#fr-9-list-mail-that-looks-like-spam) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-10 | [Check QR codes and known bad sites](#fr-10-check-qr-codes-and-known-bad-sites) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-11 | [Say that a message isn't a scam or spam](#fr-11-say-that-a-message-isnt-a-scam-or-spam) | 2026-12-24 | Built; waits for a check with a real account |
| FR-12 | [File a message into a chosen folder](#fr-12-file-a-message-into-a-chosen-folder) | 2026-12-24 | Built; waits for a check with real accounts |
| FR-18 | [Choose AI models by price and see what they cost](#fr-18-choose-ai-models-by-price-and-see-what-they-cost) | 2026-12-25 | Built; waits for a check against a real bill |
| FR-19 | [Keep people, alerts and services apart](#fr-19-keep-people-alerts-and-services-apart) | 2026-12-25 | Built; waits for a check with real accounts |
| FR-20 | [Read and answer mail on an Android phone](#fr-20-read-and-answer-mail-on-an-android-phone) | 2026-12-25 | In progress; stages in [android-plan.md](android-plan.md) |
| FR-21 | [Connect Gmail through its API on the phone](#fr-21-connect-gmail-through-its-api-on-the-phone) | 2026-12-25 | Not started; optional, after FR-20 |
| FR-22 | [Flag what a message is](#fr-22-flag-what-a-message-is) | 2026-12-26 | Built; waits for a check with real accounts |
| FR-23 | [Move secrets out of contacts](#fr-23-move-secrets-out-of-contacts) | 2026-12-26 | Built; waits for a check with real accounts |
| FR-24 | [Let the AI write rules and suggest folders](#fr-24-let-the-ai-write-rules-and-suggest-folders) | 2026-12-26 | Built; waits for a check with real accounts |
| FR-25 | [One "Mark as…" menu](#fr-25-one-mark-as-menu) | 2026-12-27 | Built; waits for a look in the installed app |
| FR-26 | [Sort senders by topic](#fr-26-sort-senders-by-topic) | 2026-12-27 | Built; waits for a check with real accounts, and the phone's screens for a build |
| FR-27 | [Trash ads, and move real mail out of Spam](#fr-27-trash-ads-and-move-real-mail-out-of-spam) | 2026-12-27 | Built; waits for a check with real accounts |
| FR-28 | [Build a rule from a message](#fr-28-build-a-rule-from-a-message) | 2026-12-27 | Built; waits for a look in the installed app |
| FR-29 | [Receive new mail as it arrives](#fr-29-receive-new-mail-as-it-arrives) | 2026-12-27 | Built; waits for a check with real accounts |
| FR-30 | [Publish the app, and let it update itself](#fr-30-publish-the-app-and-let-it-update-itself) | 2026-12-27 | Built; waits for the update key, a public repo and the first release |

## Feature requests, closed: shipped, resolved or declined

Every Request link points into [closed/](closed/), where the section lives now.

| # | Request | Requested | Outcome | Closed | Version |
|---|---------|-----------|---------|--------|---------|
| FR-5 | [See several accounts at once](closed/fr-5.md) | 2026-12-24 | Done | 2026-12-25 | 0.3.0 |
| FR-7 | [Settings panel](closed/fr-7.md) | 2026-12-24 | Done | 2026-12-25 | 0.3.0 |
| FR-8 | [Mark a sender as known](closed/fr-8.md) | 2026-12-24 | Done | 2026-12-25 | 0.3.0 |
| FR-13 | [One screen for all real mail](closed/fr-13.md) | 2026-12-24 | Done | 2026-12-25 | 0.3.0 |
| FR-14 | [Make more room for mail](closed/fr-14.md) | 2026-12-24 | Done | 2026-12-25 | 0.3.0 |
| FR-15 | [Let an AI model read listed mail](closed/fr-15.md) | 2026-12-24 | Done | 2026-12-25 | 0.3.0 |
| FR-16 | [Let the AI use URLScan](closed/fr-16.md) | 2026-12-24 | Done | 2026-12-25 | 0.3.0 |
| FR-17 | [Use the same setup on several devices](closed/fr-17.md) | 2026-12-25 | Done | 2026-12-25 | 0.3.0 |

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
| S-5 | [The phone's sign-in can change, delete and send mail](closed/s-5.md) | Medium | 2026-12-25 | Accepted | 2026-12-25 | n/a |
| S-6 | [The phone keeps the text of messages](closed/s-6.md) | Low | 2026-12-25 | Accepted | 2026-12-25 | n/a |
| S-7 | [The iCloud password can change and send mail](closed/s-7.md) | Medium | 2026-12-24 | Accepted | 2026-12-25 | 0.3.0 |
| S-8 | [The sign-in for contacts can add and delete them](closed/s-8.md) | Medium | 2026-12-26 | Accepted | 2026-12-26 | n/a |

## FR-1: Separate keys for reading and changing mail

Hold two sign-ins for an account: a read-only one for mail and contacts, and a second that is used only to change mail.

**Built** with [FR-12](#fr-12-file-a-message-into-a-chosen-folder), for Fastmail and Gmail. The guards are in [SECURITY.md](SECURITY.md#what-is-protected), and the owner accepted what the second sign-in could do in [S-3](closed/s-3.md). **Left to do:** confirm on Fastmail's token page that a token can include Email without being read-only, and leave everything else out.

- **It is optional.** Without it, the app only reads.
- **Gmail** gets a second sign-in too, instead of a wider first one, so that the code that reads mail never holds a token that can change it.
- **Masked addresses** were part of the first idea: the reading token could see them without being able to change them. They aren't read today. That is new work on its own.

## FR-2: Find real mail in Spam

Also scan the Spam folder and list messages that look genuine, so the person can rescue them. The app points them out, and can move them to the inbox since [FR-27](#fr-27-trash-ads-and-move-real-mail-out-of-spam).

**Built.** The rules are in the [README](../mail-tidy/README.md#how-it-decides). **Left to do:** see on a real account whether it finds real mail, and nothing else.

- **A matching address isn't proof.** From can be forged, and Spam is where forgeries land, so only a passed sender check counts, and one sign from [FR-3](#fr-3-flag-possible-phishing) rules a message out.
- **A sensitive topic isn't evidence**, since scams are written to look like bills and account alerts. It only narrows: list mail from a sender the person doesn't know needs one on top of the evidence, because on a real account nearly everything listed was genuine advertising.
- **Spam stays out of everything else** through its own mark on `Message`, so it can't change the reading list, delete groups, rules, counts or habits.
- **A sender without a DMARC record can still pass**, if the message carries a valid signature from the domain in its From address. That is the same proof.

## FR-3: Flag possible phishing

Review messages for signs of phishing and list the suspicious ones with a plain reason for each. Use the SPF, DKIM and DMARC results first, then the links, and a private URLScan.io scan where those leave doubt. Skip the scan when a message is already obviously phishing.

**Built, all three steps.** The signs are in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** start one URLScan check with a real key. Earlier scans are already looked up correctly.

**Links that open the sender's own site.** Services that send notices for others show one site and open their own. So does a scammer with a domain of their own who writes a bank's address in the text. The owner decided on 2026-12-26 that such a link counts less after earlier mail from the sender, and that context matters: links to social sites at the end of a message aren't suspicious, links that ask for an action are. Where a link stands in the message is not used, because the sender chooses that. The app goes by where the link leads (`is_social`) and by the words of the link and its sentence (`ACTIONS`). Those are English, so in other languages no link counts as asking.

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
- **No mail libraries, raw messages or provider spam scores.** Fastmail's and Gmail's APIs already return a message's parts and their own check. IMAP does neither, so [the phone app](#fr-20-read-and-answer-mail-on-an-android-phone) needs a library to read headers, and still asks for single parts. Raw mail would bring every attachment with it, and repeating the check here would tell DNS servers who writes to the person.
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

## FR-6: Connect Apple's iCloud Mail

Let the person connect an iCloud Mail account (icloud.com, me.com or mac.com), as they can Fastmail or Gmail.

This is Apple's mail service, not the Mail app on a Mac (confirmed by the owner, 2026-12-24). Reading the app's files would work only on a Mac, only with Full Disk Access, and in a format Apple doesn't document.

**Built on 2026-12-25; waits for a check with a real account.** How to connect it and what differs from the other services is in the [README](../mail-tidy/README.md#connect-icloud-mail). The code is `icloud.rs`, with `imap.rs` for mail, `carddav.rs` for contacts, and a `change.rs` beside each of the first two for filing.

**The owner decided:**

- **It signs in with an app-specific password**, although it can't be made read-only: see [S-7](closed/s-7.md). Approving the app with the Apple Account instead is [limited to "supported" apps](https://support.apple.com/en-us/121539), and Apple doesn't say how an app becomes one. A [developer forum thread](https://developer.apple.com/forums/thread/825772) points to a form for expressing interest.
- **It reads contacts too**, over CardDAV with the same password. IMAP has none, and without them only people the person wrote to count as known.
- **It can file mail and mark it as read**, once allowed for the account, like the other services (2026-12-25).

**How it moves a message.** iCloud lists no `MOVE`, so the app copies the message and then removes that one original. Removing just one needs `UIDPLUS`, which iCloud lists after sign-in in captures from [2020](https://bugzilla.mozilla.org/show_bug.cgi?id=1611624) and [November 2026](https://github.com/postalsys/imapflow/issues/457). [Another probe](https://mcpemails.com/connect/icloud) found neither `UIDPLUS` nor `IDLE`, but iCloud lists both only after sign-in, so it probably looked before. The app asks after sign-in, and without `UIDPLUS` it refuses to change anything. A copy has a new id, so `moved.rs` remembers where each moved message went, and marks and Undo keep working.

**What the code relies on, and how sure it is.** Apple describes little of this. The live check shows each point that is marked:

| What iCloud does | Known from | In the live check |
| --- | --- | --- |
| It can remove a single message, which filing needs (`UIDPLUS`) | The captures above | Yes |
| Most accounts sign in with the part before the @, some with the whole address. The app tries the address first | [Apple](https://support.apple.com/en-us/102525) | Yes |
| It names its folders `Sent Messages`, `Deleted Messages`, `Junk`, `Archive` and `Drafts`, without marking what each is for | The other probe | Yes |
| A new address may have only an inbox until iCloud Mail was opened once | [One report](https://github.com/unwired-dev/product/issues/2401) | Yes |
| It writes one header for each sender check, each under its own name, in the order `bimi`, `arc`, `dmarc`, `dkim-verifier`, `spf`, with others in between | [A report on 40 real messages](https://github.com/UCSLabs/mailcraft/issues/2706), and [Hyperbox's tests](https://github.com/daedlock/hyperbox/blob/5b286488f6108649e619ee43e7052bf2b4d7d22f/crates/mime/src/imip.rs#L274-L288) | Yes |
| `FETCH` with `RFC822` gives no text, and `BODY.PEEK` does | [One report](https://github.com/odysseus-dev/odysseus/issues/1961) | Yes, if texts were read |
| Contacts are at `contacts.icloud.com`, then on a host of the account's own | Several projects | Yes, if there are contacts |

**Not known:**

- **Whether an extra address can sign in.** An alias is said not to, only the main address, but no source for that could be read. So the app lets the person try, and the error for a refused sign-in mentions it.
- **Whether iCloud removes a sender's fake check.** `read_icloud_auth` ignores one below the real ones, but if iCloud ever adds none, a complete fake set would be believed. To find out, send the address a message with the header `Authentication-Results: dmarc.icloud.com; dmarc=pass`, and look at its headers.
- **An address that opens one message** on icloud.com. On a Mac, `message:` links open the Mail app, but they use the Message-ID, which the sender writes.
- **Whether a rule on icloud.com can delete.** [Apple's page](https://support.apple.com/guide/icloud/mm6b1a3f8a/icloud) says how to add one and that it can go by sender, but doesn't list the actions.

## FR-9: List mail that looks like spam

Point out ordinary spam that reached the inbox: unwanted bulk mail that isn't a scam. Before this, a sender showed up under "Could go" only after several messages.

**Built.** The rules are in the [README](../mail-tidy/README.md#how-it-decides), and `likely_spam` in `analyze.rs` applies them. **Left to do:** see that it lists no wanted mail. It listed nothing at all on the owner's two accounts, which shows that it isn't too eager, not that it finds spam.

- **Fixed rules, by the owner's choice (2026-12-24).** A word model trained on Trash was declined: it needs a full Trash, gives vaguer reasons, and people also trash real mail such as old receipts.
- **Yellow, not red**, so that red keeps meaning danger.
- **If it lists wanted newsletters**, look first at "The first mail from this sender came in the last month". It is true of everything newly subscribed to.

## FR-10: Check QR codes and known bad sites

Two ways to catch scams that the other signs miss: read the QR codes in pictures, and compare links with public lists of scam sites.

**Built, both.** What they do is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md#untrusted-data). **Left to do:** see the app read a picture from a stranger in Fastmail, and that Phishing.Database can be downloaded day after day. On the owner's accounts, no message became a possible scam because of either list or a QR code. Gmail's pictures were read. Fastmail serves them from a host whose name starts with its data center, such as `phl-www`, which the app refused at first. A picture from there downloads, but no recent unread one from a stranger was there to try.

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

Give the person buttons to correct the app: "Not a scam" under "Possible scams" and "Not spam" under "Looks like spam". On the desktop, both are now Real in [the Mark as… menu](#fr-25-one-mark-as-menu).

**Built.** What each one does is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md). **Left to do:** choose Real on real mail under "Looks like spam", and remove it. Nothing was listed as spam on the owner's accounts. The same under Scams was chosen, undone and kept through a new check.

- **"Not a scam" trusts less than "Mark as known".** Requests for money, password boxes and programs still count, because the sender's account could be broken into later.
- **The sender is covered only if confirmed.** Otherwise one press on a forged message would clear the address it poses as.
- **Marks aren't sent anywhere**, so Fastmail and Gmail don't learn from them.
- **Marks take effect at once**, "Mark as known" included, because the lists are drawn again from the saved results.

## FR-12: File a message into a chosen folder

Let the person file a message from the app's lists with one button or a couple of clicks, into folders they set up beforehand. It must suit nested folders such as Topic > Year > Month without a trip to Settings each month.

**Built**, together with Mark as read. What it does is in the [README](../mail-tidy/README.md#file-and-mark-mail), the guards in [SECURITY.md](SECURITY.md). **Left to do:** the filing checks in [TESTING.md](TESTING.md#by-hand), on Fastmail and Gmail. iCloud's are part of [FR-6](#fr-6-connect-apples-icloud-mail).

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

**Not part of this:** filing many messages at once, and rules that file by themselves. Each would be its own request. Trash and moving mail out of Spam came with [FR-27](#fr-27-trash-ads-and-move-real-mail-out-of-spam).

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

## FR-20: Read and answer mail on an Android phone

An Android app that works as an ordinary mail client and brings along what the desktop app does: the inbox split into the same groups, the scam checks, and the AI's analysis in the open message. The owner asked for this on 2026-12-25.

**In progress.** The design, the stages and what the trials showed are in [android-plan.md](android-plan.md).

The owner decided on 2026-12-25:

- **It may do everything a mail client does, in stages:** read, search, archive, move and move to Trash first, then write and send. Deleting for good and emptying Trash stay out. This is for the phone only. The desktop app keeps its limits.
- **The AI reads new inbox mail ahead of time**, after each check, once the person has chosen a model. "Needs you" depends on it.
- **Anyone can install it, by direct download.** Not through the Play Store.
- **New mail shows up at once by default**, as in other mail apps.
- **IMAP for most services, and an API where it is better**, as with Fastmail.

What the phone's sign-in and storage risk is in [S-5](closed/s-5.md) and [S-6](closed/s-6.md).

**Declined:**

- **A copy of the rules in Kotlin.** Two copies would drift apart, and here that means a missed scam.
- **An AI model on the phone.** [The benchmark](AI_BENCHMARK.md#what-the-results-say) rules out the models that would fit.
- **Google's push service.** It needs a server of our own between the mail service and the phone, which would learn when each person gets mail.
- **Code from [Hyperbox](https://github.com/daedlock/hyperbox)**, a desktop mail client in Rust. It is under the GPL, version 3 or later, so an app that is given out with its code inside has to be under the GPL too. One type both reads and changes mail, against [S-5](closed/s-5.md). Its IMAP part needs four more of its packages, and its display of mail is drawn with Qt. What its users' bug reports teach is in [android-plan.md](android-plan.md#what-other-mail-servers-do).

## FR-21: Connect Gmail through its API on the phone

Let the person connect Gmail on the phone through Google's API, as on the desktop, besides IMAP with an app password. The owner asked for this on 2026-12-25 as nice to have, not critical.

**What it would add:** a sign-in for reading that can't change mail, apart from the one that can, as the desktop has. It also works for accounts that can't make an app password: work and school accounts if their organization allows the app, and those with Advanced Protection only if Google allows it, which is unconfirmed.

**What is known:**

- **`gmail.rs` and `google.rs` already do the reading, the changes and the sign-in**, so most of the work is in the phone app. Sending is new.
- **Each person uses their own Google Cloud project**, as on the desktop. Shipping one for everybody would need [Google's review](https://support.google.com/cloud/answer/13463817) of apps that read mail.
- **Nothing is lost by switching.** The account's id is made from the service and the address, and [IMAP gives the same message id](https://developers.google.com/workspace/gmail/imap/imap-extensions) as the API, in decimal.

**To find out first:** whether Google's sign-in for desktop apps, which answers to an address on the same device, works from a browser on Android. And how new mail arrives: Gmail's own push goes through Google Cloud Pub/Sub, so the choices are asking every few minutes, or keeping IMAP for that part.

## FR-22: Flag what a message is

Let the person mark a message as legitimate, malicious, spam or something else, and have the AI and the detection rules take that into account. The owner asked for this on 2026-12-26. [FR-11](#fr-11-say-that-a-message-isnt-a-scam-or-spam) could only take suspicion away.

**Built, on the desktop.** What each flag does is in the [README](../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](SECURITY.md#untrusted-data). **Left to do:** use it on real mail, and see an AI model read a message again after a note. The phone's rules follow flags too, but it has no button for them.

Why it works as it does:

- **A flag is apart from the marks and counts for more** (`flags.rs`). It leaves an earlier "Real" or "known" in place, so taking it back restores what was there.
- **"Something else" is a note for the person and the AI.** Fixed rules can't tell what it means, so it never moves a message.
- **The AI isn't told about scam and spam flags directly.** It never reads that mail. It is told of a sign on other addresses at the same domain, along with the app's other warnings.
- **What the person said is left out of the question unless there is something to say**, so the prompt and [the benchmark](AI_BENCHMARK.md) stay valid for all other mail. How well models use it hasn't been measured.
- **An AI caution stays after the person says a message is real**, because a second reading may add a doubt but never take one away.
- **A scam's sites are remembered as registered domains**, because scammers make up new names below one they own. The owner asked for this on 2026-12-26.
- **Sites that many senders share are the risk.** Two things keep them out: a list of common ones (`MAILING_SERVICES`), and mail from companies the person has a history with, which shows that a site is shared. If a real newsletter is listed as a possible scam for its site, add the service it is sent with to that list.
- **A friend's link to such a site is only a weaker sign.** Their account may be broken into, but they may also be passing the link on to ask about it.
- **Every choice is in one menu**, since [FR-25](#fr-25-one-mark-as-menu).

## FR-23: Move secrets out of contacts

Find contacts that hold passwords, Social Security numbers or other secrets, copy those to 1Password, and then remove them from the contact.

**Built** in the desktop app, for Fastmail, Gmail and iCloud. [The README](../mail-tidy/README.md#move-secrets-out-of-contacts) says how it works, [SECURITY.md](SECURITY.md#what-is-protected) has the guards, and [S-8](closed/s-8.md) what the sign-in could do.

**The owner decided on 2026-12-26:**

- Remove from contact works only when the app has verified the record in 1Password and the person has ticked a box for that record.
- The app never deletes a contact, even one that is left nearly empty.
- Changing contacts has its own optional sign-in. iCloud has only one password, so there it is a separate yes.
- Contacts are scanned only when the person presses Check contacts.

**And on 2026-12-27:**

- The page shows the whole contact, because a username has no telltale form. Hidden text can be shown.
- The person can select more text to save. What is saved together becomes one item with labeled parts, and the app suggests the labels.
- The person can edit the contact, names too. Changes are collected, reviewed together and then saved. Taking out something that isn't in 1Password gives a warning and is allowed.

**Left to do,** by the lists in [TESTING.md](TESTING.md#by-hand):

- **Count the false alarms** on real contacts with `contact_check`, for each service.
- **Try `op` with an invented secret.** 1Password's documentation doesn't say how it asks for approval when an app that isn't a terminal calls it, and [an older version](https://1password.community/discussion/130246/1password-cli-2-error-creating-with-json) failed to create an item from standard input.
- **Change an invented contact** in each service, with its name. This also shows whether Fastmail makes the full name again from its parts, whether its token page offers Contacts without read-only access, how it stores custom fields, and whether iCloud sends notes.

**Known gaps:**

- A password without a label is sometimes missed. Labels are recognized in English only.
- Some fields have to be changed by hand: Fastmail's custom fields, notes with formatting in Gmail, and names whose parts the app can't keep in step, such as those with a phonetic form.
- Email addresses, postal addresses and other fields aren't looked through or shown.
- The phone app doesn't have this.

## FR-24: Let the AI write rules and suggest folders

**Built on 2026-12-27; waits for a check with real accounts and a real model.** What it does is in the README, under [Custom rules](../mail-tidy/README.md#custom-rules), [Suggested filters](../mail-tidy/README.md#suggested-filters) and [Rules, folders and topics from AI](../mail-tidy/README.md#rules-folders-and-topics-from-ai). "Keep it tidy" is now called "Suggested filters".

The owner decided on 2026-12-26:

- **What may be sent:** sender names and addresses, how many messages each sent and how many were deleted, a few subjects, and folder names. Never message text. A remote service needs a yes of its own, once per service, checked in Rust as well as in the window. A model on this computer or the home network needs none.
- **Rules can also list mail under Ads.** Scams come first, and contacts, alerts, medical mail and anything pinned, answered or filed stay where they are.
- **The AI suggests folders only when a button is pressed.** The fixed rules always run.

**Still to do:** the checks for rules and folders from AI in [TESTING.md](TESTING.md#by-hand). The folder suggestions are an experiment: run `folder_check` on a mailbox with folders, and decide from how often the model agrees whether to keep them.

**For whoever changes it:** the prompts are `rules.txt` and `folders.txt` in `core/src/ai/`, and what a model is told comes from `history.rs` there. The limits keep a question within `CONTEXT` in `engine.rs`. How it is guarded is in [SECURITY.md](SECURITY.md#text-aimed-at-ai-assistants).

## FR-25: One "Mark as…" menu

Put everything the person can say about a message in one drop-down button. The owner asked for this on 2026-12-27, after wondering what "Flag…" did that "Mark as scam" and "Mark as spam" didn't.

**Built, on the desktop.** What each choice does is in the [README](../mail-tidy/README.md#how-it-decides). **Left to do:** try it in the installed app, by the list in [TESTING.md](TESTING.md#by-hand).

- **It is called Take action…** since [FR-28](#fr-28-build-a-rule-from-a-message), because it also has Build rule….
- **It takes the place of seven buttons:** Mark as scam, Mark as spam, Not a scam, Not spam, Mark as known, Flag… and Remove flag. Only the choices that fit the message are shown.
- **This reverses a choice in [FR-22](#fr-22-flag-what-a-message-is).** "Mark as scam" and "Mark as spam" stood beside the other buttons because the owner looked for them there and didn't expect them behind "Flag…". The new name says what is inside. The cost, which the owner accepted, is a second click.
- **Not a scam and Not spam became Real**, because all three did the same.
- **The menu is a `<dialog>`, not a popover**, because the app supports macOS 12, whose web view has no popovers. A dialog also isn't cut off by the scrolling message it opens from.
- **The phone app is unchanged.** It has its own buttons under More.

## FR-26: Sort senders by topic

"Newsletters" is too broad for a filter. The owner asked on 2026-12-27 for topics such as Recipes, Political and Groceries, sorted by the app's rules, by AI, or both.

**Built on 2026-12-27; waits for a check with real accounts and a real model.** What it does is in the README, under [Topics](../mail-tidy/README.md#topics) and [Suggested filters](../mail-tidy/README.md#suggested-filters).

The owner decided on 2026-12-27:

- **The app's lists sort first, and AI only when a button is pressed.** The person's own choice beats both.
- **A fixed list of topics, plus the person's own.**
- **One filter for each topic,** which can name a whole website such as `amazon.com`. Changed the same day, see below.
- **Topics also show** under Ads, in custom rules, on messages and in the Android app.

**One filter for each result,** also 2026-12-27. The owner saw far too many filters, with the same topic and the same company more than once. A topic had one to delete, one to file and one for each further folder, and every sender without a topic had its own. Now senders share a filter if their mail would go to the same place. That leaves a much shorter list of cards, and the companies with no topic or folder in a closed list below them. Those aren't joined, because "Newsletters" is too broad for a filter. A sender the app can't sort is the usual reason for a long list there: sort it by topic, or add its website to `themes.rs`.

**Left to do:**

- The checks for topics in [TESTING.md](TESTING.md#by-hand). Whether a search for a website also finds its longer addresses rests on other people's accounts of Fastmail and Gmail.
- **Build the phone's screens and try them.** The Rust side is tested, but the Kotlin was written on a computer without Java or the Android tools.
- Topics from AI and of the person's own, on the phone.

**For whoever changes it:**

- In the code a topic is a `Theme`, because `Topic` in `filing.rs` is a folder to file into.
- **The lists are in `themes.rs`.** Before adding a website, check that the company's own pages are there. About 40 of the first 257 refused to be read by a program, so those rest on their domain and mail records. A wrong entry puts mail in the wrong group and costs nothing more.
- A filter is split at 1,000 characters, because Gmail's limit is said to be about 1,500 and Google doesn't document it.

## FR-27: Trash ads, and move real mail out of Spam

A Trash button on messages under Ads, and Move to Inbox on mail under Found in Spam. The owner asked for both on 2026-12-27. [FR-12](#fr-12-file-a-message-into-a-chosen-folder) had left them out.

**Built, on the desktop.** What they do is in the [README](../mail-tidy/README.md#file-and-mark-mail), the guards in [SECURITY.md](SECURITY.md#what-is-protected). **Left to do:** the checks for both in [TESTING.md](TESTING.md#by-hand), on each service.

- **Only single messages go to Trash.** On sender cards, Trash stays a mark that decides which filters are suggested. The owner chose this over moving all of a sender's mail at once.
- **No new permission is asked for.** Both are moves, which the person allowed for the account, and each needs a button press.
- **Possible scams have neither button.** The app says to delete those in the mail service.
- **In Gmail, Trash is a label** that the app adds, taking away the person's own labels so that Undo can restore exactly those. If Gmail turns out to treat that differently from its own Trash button, use its `messages.trash` request instead.
- **Taking mail out of Spam teaches the app nothing about the sender**, and the app can't tell whether the mail service learns from it.

## FR-28: Build a rule from a message

Build rule… on every message, in the menu that was "Mark as…". The owner asked for it on 2026-12-27, chose the name "Take action…", and wanted it to offer both a custom rule and a filter for the mail service.

**Built, on the desktop.** What it does is in the [README](../mail-tidy/README.md#build-a-rule-from-a-message). **Left to do:** try it in the installed app, by the list in [TESTING.md](TESTING.md#by-hand).

- **No filter is offered for a possible scam or an unconfirmed sender**, because the address may be forged and the filter would delete the real sender's mail.

## FR-29: Receive new mail as it arrives

New mail comes in and is sorted by itself, so that the whole mailbox doesn't have to be read again each time. The owner asked for it on 2026-12-27.

**Built, on the desktop.** What it does is in the [README](../mail-tidy/README.md#receive-new-mail), the guards in [SECURITY.md](SECURITY.md#untrusted-data). **Left to do:** the checks for new mail in [TESTING.md](TESTING.md#by-hand), on each service. Not known until then: whether Fastmail's event stream takes an API token, whether iCloud still offers `IDLE`, and whether notifications work in an app that is only signed on this computer.

- **It sorts and suggests only.** The owner chose this over having the app file or mark new mail by itself.
- **The app keeps running when the window is closed.** The owner chose this over receiving mail only while it is open.
- **Desktop only.** The phone gets its own way of doing this, in [Stage 3](android-plan.md#stages).
- **Gmail is asked every 30 seconds.** Its push needs a Pub/Sub topic in each person's Google Cloud project, and Google recommends asking for apps that are installed on a computer.
- **An update has to end where a full check would.** A full check still runs once a week, in case one didn't.

## FR-30: Publish the app, and let it update itself

People can download the app from GitHub, and it installs new versions by itself. The owner asked for it on 2026-12-27.

**Built, on the desktop.** What it does is in the [README](../mail-tidy/README.md#updates), the guards in [SECURITY.md](SECURITY.md#untrusted-data), and how to release in [TESTING.md](TESTING.md#releasing-a-version). **Left to do:** the owner makes the update key and the repo public, then a first release and a second one that the first updates to.

The owner decided:

- **This repo becomes public, under GPL-3.0.** An app can't download updates from a private one without a sign-in inside it that anyone could take out. The other choice was a second repo for downloads only.
- **Mac with Apple Silicon, and Linux as `.deb`, `.rpm` and AppImage.** Windows waits until someone has tried the app there.
- **No Apple membership for now.** The price is the block at the first install, and perhaps a question about saved sign-ins after each update.
- **Updates install by themselves**, with a choice to turn that off. A Linux package can't, since the system asks for a password.

Phone releases must not be marked as the latest release on GitHub. The desktop app looks there, and would find no update file.
