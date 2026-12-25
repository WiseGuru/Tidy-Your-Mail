## TR-1: Real mail from known organizations is listed as doubtful

On a real Gmail account, genuine mail from USPS, google.com and similar senders was still in what the owner called "the suspicious area". Seen on 2026-12-24 with commit `085cafa`, scanning the newest 2,000 messages.

**Not known:** which list it was, "Look at these carefully" or "Possible scams". They have different causes and different costs: the first is noise, the second calls real mail a scam. Each message shows its reasons on screen, so read those first.

**If it is "Look at these carefully"** (`reading_lists` in `analyze.rs`, `automated.rs`):

- `google.com` is in `SHARED_SITES`, so `Senders::automated` never counts its unmarked mail as automated. Recent mail from it is then listed as "Doesn't look like a mailing list". The list was written for the phishing rules, where a shared site can't vouch for a link. Personal providers may need a list of their own.
- The subject has a topic word, such as "your package" or "security alert". That is the intended behavior, so the question would be whether the list should show it.
- Unmarked mail with only one sign of being automated.

**If it is "Possible scams"** (`Known::signs` in `phishing.rs`), a message needs one strong sign or two weak ones:

- **Known name.** Names are collected from every known address, so a two-word organization name counts as a person's. If the owner ever wrote to one address of an organization, unmarked mail under the same name from its other addresses gets this strong sign.
- **Mismatched link.** Tracking links show the organization's site and open a mailing service's. It is a strong sign, but text is read only after another sign, so something else must come first.
- **Failed check.** Forwarding breaks DMARC for real mail. Check whether this account receives forwarded mail.
- **Urgent wording or a different reply address.** Two weak signs are enough, and organizations often have both.

**To tell them apart:** if the reasons on screen don't settle it, have `live_check` print how often each reason occurs in each list. The reasons are the app's own sentences, so the counts are safe to share.

**Don't fix it by** trusting a list of well-known names or domains by itself, since those are the ones scams imitate. A passed sender check together with the domain is a different matter. Gmail's categories are also out: see the conventions in [CLAUDE.md](../../CLAUDE.md#conventions).

**Mechanism.** The list was "Look at these carefully", and the reason was "Doesn't look like a mailing list". `Senders::automated` took automated notices for possible personal mail, in two ways:

- **One list used for two questions.** `SHARED_SITES` answered "can a link here lead to anything?" for the phishing rules, and was reused for "can anyone have an address here?". `google.com` is a yes to the first and a no to the second, so its unmarked mail was ruled personal before any sign was looked at.
- **A missing role name.** `auto-reply` wasn't recognized as a role, so such an address had only one of the two signs needed, however often it wrote.

Counts over the saved Gmail details, without reading any mail, showed that these two gaps explained the mail reported, and that all of it had passed the sender check. The list never said so.

**Fix.** `phishing.rs` keeps personal providers and page hosts apart, and only personal providers are exempt from the automated-mail signs. `automated.rs` recognizes automatic-reply addresses. The careful list says when the mail service confirmed an address. The owner also asked for a way to mark a sender as known: [FR-8](../ROADMAP.md#fr-8-mark-a-sender-as-known).

**Found on the way.** Knowing one address of an organization would have made its name on any other address a strong scam sign, as suspected above under "Known name". A confirmed address at the same domain no longer counts, except at personal providers.
