## FR-5: See several accounts at once

Let the person connect more than one account, keep what was read from each, and see them all in one window without disconnecting or reading everything again.

**Built.** What it does is in the [README](../../mail-tidy/README.md#several-accounts-and-settings), what is saved in [SECURITY.md](../SECURITY.md#unguarded-and-why). **Left to do:** carry over a real sign-in, use two real accounts, and disconnect one.

The owner decided on 2026-12-24:

- **Mail details may be saved on this computer, for every account.** Local storage isn't treated as a trust boundary: Thunderbird, Outlook and Apple's Mail app also keep mail there, mostly unencrypted. This goes further than [S-2](s-2.md), which covered only Gmail's details.
- **The accounts share one combined list**, with the account shown on each message.
- **Known people are shared**: contacts, people written to and marked senders.

Why it works as it does:

- **Everything drawn from an account's own mail stays with it**: deleting habits, delete groups, rules, history with a company, and who is a new sender. Rules are made inside each service.
- **Each account's file holds only its own people.** They are combined when shown, so disconnecting one account leaves nothing of it in another.
- **Mail in Spam counts as real only once its text was read.** Sharing people can make a sender known after the last check, when their mail in Spam hadn't been looked at.
- **Results from older scam rules aren't shown.** `FINDINGS_VERSION` in `phishing.rs` decides, so raise it when what is kept from a text changes.
- **One thing at a time.** Checking, connecting and disconnecting change the same files, so a second one is refused. A long first Gmail check therefore blocks adding an account.
- **Fastmail's texts are downloaded again at every check.** Reusing the saved findings would avoid it.

**Closed on 2026-12-25**, checked in an isolated copy of the app on Linux, with the owner's two real accounts. Sign-ins saved the way the one-account version kept them were carried over for both services, and the old Gmail details were taken over, so the first check took under a minute instead of about ten. Both accounts shared the lists, and each message named its account. Disconnecting one left the other's lists as they were and removed every file of its own. After the last one, no file or key was left, and the practice mailbox showed.
