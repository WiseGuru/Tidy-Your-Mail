# Testing

Update this when a test layer, a check or a known Linux problem changes.

## Layers

| Layer | What it proves | Real account? |
| --- | --- | --- |
| Core tests (`npm test`) | Paging, protections, scam signs, read-only limits, the exact form of every change to mail, saving and combining accounts, setup files, lists of scam sites, QR codes, sign-in and URLScan, against fake servers | No |
| Keyring test | Both sign-ins of an account, the URLScan key and an AI key can be saved, replaced and removed | No |
| Script tests (`npm run test:scripts`) | The engine download keeps the right files and refuses a changed one, and the AI benchmark scores correctly | No |
| [AI benchmark](AI_BENCHMARK.md) | How well each model reads mail with the app's own prompt and checks | No, unless you add your own |
| [Live check](../mail-tidy/README.md#check-a-real-account-from-the-terminal) | The mail code works with the real service, without the window | Yes, prints counts only |
| By hand, below | The app works as a person would use it | Yes |

The keyring test needs a working password store, so it only runs when asked. It uses a name of its own there, and leaves real sign-ins alone:

```bash
cargo test --manifest-path src-tauri/Cargo.toml -- --ignored
```

Two core tests download the lists of scam sites and the list of AI prices, and also only run when asked. They fail if a list has moved, if a list of scam sites names a site that a lot of ordinary mail comes from, or if the prices leave out a model the app fills in:

```bash
cargo test --manifest-path core/Cargo.toml -- --ignored
```

### The app without a real account

To run the built app without touching the saved sign-ins, give it a session of its own. On Linux, start it under `dbus-run-session` with `XDG_DATA_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` pointing to empty folders. On a Mac, start the program inside the app with `HOME` and `CFFIXED_USER_HOME` pointing to an empty folder:

```bash
T=$(mktemp -d); HOME=$T CFFIXED_USER_HOME=$T "src-tauri/target/release/bundle/macos/Mail Tidy.app/Contents/MacOS/mail-tidy"
```

It opens the practice mailbox. Done, Later, Mark as read and File work there, but only until it closes, and nothing is moved.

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
- Where changes aren't allowed, the button says Done, and there is no File button.
- With many messages, the list and the chosen message scroll, and Done stays in view. When the message is under the list, the page scrolls instead.
- Mark a person as known under "Not sure": they move up to Others you know at once. Remove the mark, and they move back. A company moves to Services you use instead.
- Under "Read these", no company is among Your contacts or Others you know, and no person is under Services you use. "Act soon" has only real alerts, and no newsletter.
- Press Not a scam and Not spam: each message leaves its list at once. Check mail again, and it stays that way. Undo or Remove brings it back. Nothing moves in the mail service.
- After closing and reopening, it shows the last results with their date, then checks again without asking to sign in. The page doesn't jump when the check ends.

Filing and marking, for each service. Use messages that don't matter:

- Under File and mark mail in Settings, a read-only token and a sign-in for another account are refused. The right one is accepted, and your folders are listed with the right layout suggested.
- File a message into a folder by year and month: it leaves the inbox, is in the right folder and is still unread. A missing month folder is made once, inside the right year.
- Undo puts it back in the inbox. Do the same from the archive.
- Another folder works, and so does the one-click button on the sender's next message.
- Mark as read, then Undo: the mail service shows it as read, then as unread.
- Move a message yourself, then file it in the app before checking mail again: the app refuses and says where it is.
- Press Mark as read on several messages quickly. All of them end up read.
- Turn off the network and file a message: it comes back with the reason.
- After Stop changes, Done is back and File is gone. Disconnect removes the second sign-in too.

With both services connected:

- Each message names the right account, and Open goes to that account.
- "Could go" and "Keep it tidy" have a part for each account.
- With one sign-in revoked in the mail service, the other account still updates. Sign in again fixes the first, without reading all of its mail again.
- Disconnect removes only that account. After the last one, the practice mailbox shows, and reopening stays there.

In Settings, once:

- Dark, Light and Match the computer each apply at once and are kept after reopening, with no white flash before a dark window.
- The URLScan key can be added, replaced and removed.
- The text size slider applies while it is dragged and works with the arrow keys, and the size is kept after reopening.

Moving the setup, once, with a second computer or a second user on this one:

- Save setup without sign-ins, and open the file there: accounts, marks, cleared messages, folders and settings arrive, and each account asks to sign in again.
- Save it with sign-ins: each account is checked right away. Where filing was allowed, File works there too.
- A wrong password is refused, and so is a file that isn't a setup.
- Open the same file again on a computer that is in use: nothing chosen there changes.

The layout, once:

- Drag the window from large to its smallest and back, at 70%, 100% and 140% text. Nothing is cut off or scrolls sideways, and Settings stays in view. Text shrinks only once the window is small, and grows back.
- During a check, its progress is at the bottom left, and the lists don't move.
- With the network off, Check mail again turns the number beside Alerts red, and the page gives the reason.

After updating from a version that could only connect one account, once:

- The account is still connected. For Gmail, the first check is as fast as before.

In the live check's output:

- Most "Sender checks" passed, and few are unclear, untrusted or missing. Many unclear ones mean the result isn't in a header `read_auth` looks at. Many untrusted ones mean the service uses a name `read_auth` doesn't expect.
- "Act soon" lists few messages. Many mean that a phrase in `CRITICAL_PHRASES` or `CRITICAL_PAIRS` is too common.
- "Reasons in" shows how often each reason was given in each list. If one reason accounts for real mail in "Possible scams", lower its weight in `phishing.rs`. The counts are safe to share.
- "Notice" lines say how many pictures were looked at for QR codes, and don't say that a list of scam sites is missing. If no picture from Fastmail is ever read, compare `downloadUrl` in its session with `trusted_for_downloads`.
- "Web address shape" matches the address bar when a message is open in the browser. Compare the lengths. Gmail's own page shows a longer id, so for Gmail only the Open test counts.

AI reading, once with each of the three choices:

- "Try it and save" reports the practice message. A wrong key, a wrong address and a file that isn't a model each give a reason, and nothing is saved.
- After saving, messages under "Read these" get summaries, those that need you are under "Needs you" in their own color (from your contacts, first in that group), and Stop reading works.
- Possible scams and "Looks like spam" have no AI summary.
- With a model file, close the app while it reads, and once end it from the system monitor (Activity Monitor on a Mac): no `llama-server` is left running.
- With a remote service, Find models lists models with prices. Typing part of a name shortens the list, and picking one fills in the Model box.
- After a run, Settings shows its messages and cost. The next day, the cost for the day before is close to what the service's own page says.
- No AI removes every summary, and the `ai-*.json` files in the app's data folder are gone. The AI use in Settings stays.
- Show headers works on a message under "Read these" and on a possible scam, with AI reading off.

URLScan, once:

- With AI reading on, a doubtful message with links gets a result or "The AI thinks a check of this site would help", and the URLScan account shows no new scan.
- A wrong key is refused. With a real one, a check finishes and appears in the URLScan account as private.
- "Not phishing, remove scan" opens that scan's page, and the page has a Report button.

Gmail only:

- Cancelling a sign-in works, and connecting afterwards succeeds.
- A second scan is much faster than the first, and "Checking who you write to" is gone or brief.
- After writing to a sender listed under "Could go", the next scan no longer lists them there.
- The `.json` files in `~/.local/share/app.mailtidy.desktop/` (on a Mac, `~/Library/Application Support/app.mailtidy.desktop/`) have mode 600. The account's own are gone after Disconnect, and all of them after the last one.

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
| Automated mail under "Not sure" is about something important, not advertising | Not run | Not run in the app since the [TR-1](closed/tr-1.md) fix |
| Possible scams, "Looks like spam" | Not run | Not run |
| Done, Later, Undo and Put back | Not run | Not run |
| File, Mark as read | Not run | Not run |
| Mark a sender as known, Not a scam, Not spam | Not run | Not run |
| Act soon, Services you use | Not run | Not run |
| Sender checks, Found in Spam | Not run | Not run |
| By hand: unread count unchanged | Not compared; the token used was read-only | Not run |

URLScan has not been tried with a real key. A setup file was moved between two sets of empty folders with an invented account, without sign-ins. QR codes and the lists of scam sites have not been tried with real mail.

The build, the core tests and the keyring test pass. With invented mail and no real account, the app reopened and disconnected two accounts correctly, opened dark without a white flash, and kept Done and Later after reopening. Fastmail reports a read-only token as read-only, so the app's warning about tokens that can change mail is reliable for them.

If the window is blank or closes with "Error 71", start the app with `__NV_DISABLE_EXPLICIT_SYNC=1`, or failing that `WEBKIT_DISABLE_DMABUF_RENDERER=1`. These are [Tauri's suggestions](https://v2.tauri.app/develop/debug/linux-graphics/) for NVIDIA; the test machine starts without them.

## State on macOS

Tested on macOS 26.6 on Apple Silicon, without a real account. Nothing in the by-hand list has been done on a Mac yet.

| Check | Result |
| --- | --- |
| Core, script and keyring tests, and the two that download lists | Passed |
| `npm run build` makes an app and a disk image with a valid ad-hoc signature | Passed |
| The app opens from the disk image with an empty home folder | Passed; its contents were not looked at |
| The page in the Mac's WebKit with practice mail: light, dark and the smallest window | Passed |
| The built-in engine reads invented mail on the graphics card | Passed with a small model, through the AI benchmark and not the app |
| No `llama-server` is left after a normal end or a forced one | Passed, also through the benchmark |
| Installing on another Mac, past the block on unknown apps | Not run |

The engine needs macOS 13.3, and the app itself is set to open from 12.0. Neither has been tried on anything older than 26.6.

## State on Windows

The engine for Windows is downloaded and checked by the same script, but nobody has built or started the app there.
