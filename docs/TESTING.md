# Testing

Update this when a test layer, a check or a known Linux problem changes.

## Layers

| Layer | What it proves | Real account? |
| --- | --- | --- |
| Core tests (`npm test`) | Paging, protections, scam signs, read-only limits, saving and combining accounts, sign-in and URLScan, against fake servers | No |
| Keyring test | Sign-ins and the URLScan key can be saved, replaced and removed | No |
| [Live check](../mail-tidy/README.md#check-a-real-account-from-the-terminal) | The mail code works with the real service, without the window | Yes, prints counts only |
| By hand, below | The app works as a person would use it | Yes |

The keyring test needs a working password store, so it only runs when asked. It uses a name of its own there, and leaves real sign-ins alone:

```bash
cargo test --manifest-path src-tauri/Cargo.toml -- --ignored
```

### The app without a real account

To run the built app without touching the saved sign-ins, give it a session of its own: start it under `dbus-run-session` with `XDG_DATA_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` pointing to empty folders. It opens the practice mailbox. Done and Later work there, but only until it closes.

## By hand

Use a built app (`npm run build -- --debug --no-bundle`, then `src-tauri/target/debug/mail-tidy`). `npm run dev` loads the page from a local server, so it may not exercise the packaged content policy.

For each service:

- The app connects, shows progress and finishes a scan with the right account name.
- One "Could go" sender, one person under "Read these" and one copied search all look right in the mail service.
- The unread count in the mail service hasn't changed, allowing for new mail.
- Open works for a message in the inbox, one in a folder and one in Spam: the right message, in the right account.
- Under "Could go", tick several senders and press Trash in the bar: all of them turn red, and nothing moves in the mail service.
- "Possible scams" and "Looks like spam" have no wanted mail in them, and everything under "Found in Spam" is genuine.
- Open works for a message under "Looks like spam".
- Under "Read these", press Done on one message and Later on another: the next one comes up each time, and neither changes in the mail service. Undo and Put back return them. After reopening, both are still cleared, and the next day the Later one is back.
- With many messages, the list and the chosen message scroll, and Done stays in view.
- Mark a sender as known under "Not sure": they move up to people you know at once. Remove the mark, and they move back.
- Press Not a scam and Not spam: each message leaves its list at once. Check mail again, and it stays that way. Undo or Remove brings it back. Nothing moves in the mail service.
- After closing and reopening, it shows the last results with their date, then checks again without asking to sign in. The page doesn't jump when the check ends.

With both services connected:

- Each message names the right account, and Open goes to that account.
- "Could go" and "Keep it tidy" have a part for each account.
- With one sign-in revoked in the mail service, the other account still updates. Sign in again fixes the first, without reading all of its mail again.
- Disconnect removes only that account. After the last one, the practice mailbox shows, and reopening stays there.

In Settings, once:

- Dark, Light and Match the computer each apply at once and are kept after reopening, with no white flash before a dark window.
- The URLScan key can be added, replaced and removed.

After updating from a version that could only connect one account, once:

- The account is still connected. For Gmail, the first check is as fast as before.

In the live check's output:

- Most "Sender checks" passed, and few are unclear, untrusted or missing. Many unclear ones mean the result isn't in a header `read_auth` looks at. Many untrusted ones mean the service uses a name `read_auth` doesn't expect.
- "Reasons in" shows how often each reason was given in each list. If one reason accounts for real mail in "Possible scams", lower its weight in `phishing.rs`. The counts are safe to share.
- "Web address shape" matches the address bar when a message is open in the browser. Compare the lengths. Gmail's own page shows a longer id, so for Gmail only the Open test counts.

URLScan, once:

- A wrong key is refused. With a real one, a check finishes and appears in the URLScan account as private.
- "Not phishing, remove scan" opens that scan's page, and the page has a Report button.

Gmail only:

- Cancelling a sign-in works, and connecting afterwards succeeds.
- A second scan is much faster than the first, and "Checking who you write to" is gone or brief.
- After writing to a sender listed under "Could go", the next scan no longer lists them there.
- The `.json` files in `~/.local/share/app.mailtidy.desktop/` have mode 600. The account's own are gone after Disconnect, and all of them after the last one.

## State on Linux

Tested on Ubuntu 26.04, KDE on Wayland, NVIDIA, WebKitGTK 2.52.6.

| Check | Fastmail | Gmail |
| --- | --- | --- |
| Live check | Passed | Not run; the app itself was used |
| By hand: connect and scan | Passed | Passed |
| By hand: copy, reopen without signing in | Passed | Not run |
| By hand: cancel a sign-in, faster second scan | Does not apply | Not run |
| Saved mail details have mode 600 | Does not apply | Passed |
| By hand: Disconnect | Not run | Not run |
| Sign-in carried over from a version with one account | Not run | Not run |
| Two accounts together | Not run | Not run |
| Open a message | Not run | Passed for "Read these"; Spam not tried |
| "Not sure" has no automated mail without an important subject | Not run | Not run in the app since the [TR-1](closed/tr-1.md) fix |
| Possible scams, "Looks like spam" | Not run | Not run |
| Done, Later, Undo and Put back | Not run | Not run |
| Mark a sender as known, Not a scam, Not spam | Not run | Not run |
| Sender checks, Found in Spam | Not run | Not run |
| By hand: unread count unchanged | Not compared; the token used was read-only | Not run |

URLScan has not been tried with a real key.

The build, the core tests and the keyring test pass. With invented mail and no real account, the app reopened and disconnected two accounts correctly, opened dark without a white flash, and kept Done and Later after reopening. Fastmail reports a read-only token as read-only, so the app's warning about tokens that can change mail is reliable for them.

If the window is blank or closes with "Error 71", start the app with `__NV_DISABLE_EXPLICIT_SYNC=1`, or failing that `WEBKIT_DISABLE_DMABUF_RENDERER=1`. These are [Tauri's suggestions](https://v2.tauri.app/develop/debug/linux-graphics/) for NVIDIA; the test machine starts without them.
