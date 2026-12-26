## FR-8: Mark a sender as known

Let the person mark a sender under "Look at these carefully" as known, and warn them if mail from a marked sender could be an impersonation. Requested while settling [TR-1](tr-1.md).

**Built.** What a mark does is in the [README](../../mail-tidy/README.md#how-it-decides), the guards in [SECURITY.md](../SECURITY.md). **Left to do:** mark and remove a real sender.

- **A mark covers one address, not a domain.** An organization with many addresses needs a mark for each. A whole domain would be a wider promise, and at a personal mail provider it would cover strangers.
- **The warning is only for marked senders.** The owner asked for it there. Some real mail has no recorded check, so warning about contacts and people written to could flag genuine mail.
- **It uses the result the mail service recorded**, not a lookup of the domain's DMARC policy. A pass counts even where the policy is "none", because a forgery of that address would fail.
- **No "Mark as known" under "Possible scams"**, where a wrong press costs the most. [FR-11](../ROADMAP.md#fr-11-say-that-a-message-isnt-a-scam-or-spam) has a safer button there.
- **Marks count in every account**, by the owner's choice with [FR-5](fr-5.md). There is one list, and disconnecting the last account deletes it.

**Closed on 2026-12-25**, checked in an isolated copy of the app on Linux, with the owner's two real accounts. A marked sender moved out of "Not sure", moved back once the mark was removed, and the mark survived reopening and a full new check.
