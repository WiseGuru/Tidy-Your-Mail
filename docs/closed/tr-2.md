## TR-2: A real bank alert isn't listed

A genuine alert, "Did you make this purchase?", from a bank's `alerts@` address with 60 earlier messages, shows up nowhere in the app. The person has to act on such a message, so hiding it matters more than most mistakes.

**Seen** on 2026-12-24 while testing invented mail for [FR-15](#fr-15-let-an-ai-model-read-listed-mail). Adding "Security alert:" to the subject makes the same message appear under "Not sure".

**What is known.** The address counts as automated, because it is a role address that has sent three or more messages. `reading_lists` in `analyze.rs` then lists the message only if its subject has a phrase from `SENSITIVE`, and this one has none. The text isn't considered, because advertising mentions the same things in passing.

**What to find out:**

- How much real mail this hides, and of what kind. Count by sender and reason, without showing any of it.
- Which evidence would list such mail without letting advertising in. Ideas: more phrases for card and fraud alerts, or looking at the text when the sender check passed and the person has kept earlier mail from the address.
- Whether an AI model should see automated mail that isn't listed. That sends it more mail, so it is the owner's decision.

**Mechanism.** Counts over the saved details of real accounts, without showing any mail, found two gaps in `reading_lists`:

- **Missing wording.** `SENSITIVE` had bills and sign-ins, but almost nothing about card, fraud or declined payment alerts.
- **A rule for advertising used on all automated mail.** Only the subject counted, because advertising mentions important things in passing. But some automated mail isn't marked as list mail and comes from a confirmed address, and there the first lines often say what the subject doesn't. "Looks like spam" does look at the first lines and leaves such mail out, so it was listed nowhere.

Most of the hidden mail is marked list mail, and hiding that is intended. Alerts were a small part of the rest.

**Fix.** `SENSITIVE` has phrases for card, fraud, payment and "action needed" alerts. They also protect mail from being suggested for deletion. For confirmed mail that isn't marked as list mail, `reading_lists` also looks at the first lines, for every topic but deliveries. Phrases that advertising uses too, such as "your purchase" and "confirm your", were left out.

**Declined** by the owner on 2026-12-25:

- **Listing other notices**, such as statements, "message from" and renewals. They would add more messages than the alerts do, and few need action.
- **Listing more delivery updates.** They are the largest group, and most need no action. "Your package" and "your order" are common in first lines, which is why deliveries don't count there.
- **Showing an AI model the automated mail that isn't listed.** That would send it far more mail, most of it marked list mail. A model reads only what the fixed rules list.
