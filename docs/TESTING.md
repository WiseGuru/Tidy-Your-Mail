# Testing

Update this when a test layer, a check or a known Linux problem changes.

## Layers

| Layer | What it proves | Real account? |
| --- | --- | --- |
| Core tests (`npm test`) | Paging, that reading only what changed ends where a full check would, waiting for word of new mail, what may be in a notification, protections, scam signs, read-only limits, the exact form of every change to mail, saving and combining accounts, setup files, lists of scam sites, QR codes, sign-in and URLScan, finding secrets in contacts and changing contacts and the exact form of their removal, against fake servers and a stand-in for 1Password | No |
| Dovecot tests | With a real mail server, reading over IMAP leaves mail unchanged, and filing moves only the one message | No |
| Phone tests, core (`--features phone,stand-in`) | The exact form of every change that only the phone may ask for, in JMAP, IMAP and Gmail's labels, and that a refusal or a cut connection loses no mail | No |
| Phone tests, `mobile/` | Sync, groups, the queue of changes, undo, cleaning of HTML, what each button may do, and which mail an AI model gets, against a mail service in memory and an AI service on this computer | No |
| Phone tests, `android/` | Names of attachments, numbers of links, code style, Android's own checks, and what the manifest may ask for | No |
| Keyring test | Every sign-in of an account, the URLScan key and an AI key can be saved, replaced and removed. On a Mac, also that they share one Keychain entry and that entries from earlier versions are moved into it | No |
| Script tests (`npm run test:scripts`) | The engine download keeps the right files and refuses a changed one, no two functions of the window share a name, a release needs one version everywhere and a signed download for each kind of app, and the AI benchmark scores correctly | No |
| [AI benchmark](AI_BENCHMARK.md) | How well each model reads mail with the app's own prompt and checks | No, unless you add your own |
| [Live check](../mail-tidy/README.md#check-a-real-account-from-the-terminal) | The mail code works with the real service, without the window. With `saved`, how the rules sort everything the app last read | Yes, prints counts only |
| [Contact check](../mail-tidy/README.md#check-a-real-account-from-the-terminal) | Contacts can be read from the real service, and how many secrets the rules find | Yes, prints counts only |
| By hand, below | The app works as a person would use it | Yes |

The keyring test needs a working password store, so it only runs when asked. It uses a name of its own there, and leaves real sign-ins alone:

```bash
cargo test --manifest-path src-tauri/Cargo.toml -- --ignored
```

Two core tests download the lists of scam sites and the list of AI prices, and also only run when asked, by the word `list` in their names. They fail if a list has moved, if a list of scam sites names a site that a lot of ordinary mail comes from, or if the prices leave out a model the app fills in:

```bash
cargo test --manifest-path core/Cargo.toml list -- --ignored
```

Two core tests use invented mail in Dovecot, a real mail server for IMAP. One checks that reading changed nothing there. The other files a message, puts it back and marks it as read, and checks that the messages around it stay. Start the server, run the tests, and stop the server:

```bash
podman run --rm -d --name mail-tidy-dovecot -p 127.0.0.1:31143:31143 -e 'USER_PASSWORD={PLAIN}secret' docker.io/dovecot/dovecot
cargo test --manifest-path core/Cargo.toml real_mail_server -- --ignored
podman stop mail-tidy-dovecot
```

### The app without a real account

To run the built app without touching the saved sign-ins, give it a session of its own. On Linux, start it under `dbus-run-session` with `XDG_DATA_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` pointing to empty folders. On a Mac, start the program inside the app with `HOME` and `CFFIXED_USER_HOME` pointing to a folder that holds only an empty Keychain. Without one, the app says that the password store isn't available. The parentheses keep your own Keychain out of it:

```bash
(
  export HOME=$(mktemp -d); export CFFIXED_USER_HOME=$HOME; K=$HOME/Library/Keychains/login.keychain-db
  mkdir -p "$HOME/Library/Preferences" "$HOME/Library/Keychains"
  security create-keychain -p test "$K" && security list-keychains -s "$K" && security default-keychain -s "$K" &&
    "src-tauri/target/release/bundle/macos/Mail Tidy.app/Contents/MacOS/mail-tidy"
)
```

It opens the practice mailbox. Done, Later, Mark as read, File, Trash and Move to Inbox work there, but only until it closes, and nothing is moved.

### The phone app

From `mail-tidy/`. `JAVA_HOME` has to be a JDK 21, and `android/local.properties` holds `sdk.dir=` with the place of the Android SDK. [The plan](android-plan.md#toolchain) lists the other tools.

```bash
cargo test --manifest-path core/Cargo.toml --features phone,stand-in
cargo test --manifest-path mobile/Cargo.toml
cd android && ./gradlew :app:testDebugUnitTest :app:detekt :app:lintDebug :app:assembleDebug -Pabis=arm64-v8a
./gradlew :app:processReleaseManifest && node scripts/check-manifest.mjs
```

The app is then in `app/build/outputs/apk/debug/`. It is signed with this computer's debug key, so a phone takes updates only from the same computer. With `apkSyncDir=` in `local.properties`, each debug build is copied to that folder too.

After changing a version in `gradle/libs.versions.toml`, run the same tasks once with `--write-verification-metadata sha256`, and look at what changed in `gradle/verification-metadata.xml`.

**In the emulator, without a real account:** start Dovecot as above, but with `-p 127.0.0.1:31993:31993`. Build with `-PstandIn=true -Pabis=x86_64`, install the app, and let it reach this computer:

```bash
adb shell pm grant app.mailtidy.android.debug android.permission.ACCESS_LOCAL_NETWORK
```

Connect "Another service" with any address, the server `10.0.2.2`, port 31993 and the password `secret`. Without the permission, "Connecting" ends only after a minute, because Android 17 drops what an app sends to the local network.

## By hand

Use a built app (`npm run build -- --debug --no-bundle`, then `src-tauri/target/debug/mail-tidy`). `npm run dev` loads the page from a local server, so it may not exercise the packaged content policy.

For each service:

- The app connects, shows progress and finishes a scan with the right account name.
- One Ads sender, one person under Worth reading and one copied search all look right in the mail service.
- The unread count in the mail service hasn't changed, allowing for new mail.
- Open works for a message in the inbox, one in a folder and one in Spam: the right message, in the right account.
- Each message shows the folder it is in, in the list and beside its date: one in the inbox, one in a folder and one in Spam. In Gmail, one with a label shows Inbox and the label, and an archived one without a label shows All Mail.
- Under Ads, tick several senders and press Trash in the bar: all of them turn red, and nothing moves in the mail service.
- Scams and "Looks like spam" have no wanted mail in them, and everything under "Found in Spam" is genuine.
- Open works for a message under "Looks like spam".
- Unread list mail that came today is on some page, most of it under Ads, New list mail. Open and Take action… work there.
- Mail whose sender the mail service couldn't confirm is under Review, Unverified, and says why. Done, Later and Undo work there, and none of it is under New list mail.
- Under Worth reading, press Done on one message and Later on another: the next one comes up each time, and neither changes in the mail service. Undo and Put back return them. After reopening, both are still cleared, and the next day the Later one is back.
- Where changes aren't allowed, the button says Done, and there is no File, Move to Inbox or Trash button on a message.
- With many messages, the list and the chosen message scroll, and Done stays in view. When the message is under the list, the page scrolls instead.
- Under Review, press Take action… and choose Known sender for a person: they move to Others you know, under Worth reading, at once. Remove the mark, and they move back. A company moves to Services you use instead.
- Under Worth reading, no company is among Your contacts or Others you know, and no person is under Services you use. "Act soon" has only real alerts, and no newsletter.
- The USPS daily digest, medical mail and mail that matches a custom rule are under Worth reading, and none of it is under Ads or Review. Advertising isn't there. Fake USPS mail is under Scams or Review.
- Under Custom rules, add a rule with a word from the subject of a message under Review: it moves to Worth reading, under Your rules, at once. Edit the rule so that it no longer matches, and the message moves back. Remove the Porsche Club rule, reopen the app, and it stays gone.
- Edit the rule to list under Ads: its messages move to Ads, under Your rules, and Open and Take action… work there. A message from a contact, an alert and a possible scam that match it stay where they are.
- Press Done under Review, go to Worth reading and press Undo: Review comes back with the message chosen.
- Under Scams and "Looks like spam", press Take action… and choose Real: each message leaves its list at once. Check mail again, and it stays that way. Remove flag or Remove brings it back. Nothing moves in the mail service.
- Under Worth reading, press Take action… and choose Scam: the message moves to Scams with the reason, and so does the sender's other mail if the app says it counts for them. Undo brings all of it back. Spam does the same under Ads.
- After marking a scam with a link, its site is at the bottom of Scams, and other mail that leads there is a possible scam too. No newsletter service or real company is in that list. Remove takes the site back.
- Take action… opens beside its button, all of it inside the window, also in a small window and with large text. The Up and Down keys move through it. Esc, a click beside it and scrolling close it, and nothing changes.
- Flag a contact's message as a scam: only that message moves. Real isn't offered for one the app doesn't doubt.
- Take action…, Build rule…: the first choice opens a new rule with the sender filled in, and the second shows a search that finds only that sender. It is there on sender cards under Ads too. A possible scam and an unverified message offer only the first, and say why.
- Under Suggested filters, no folder is named by two cards, and one card has all mail to delete. Keep takes a sender out and leaves the page where it was. Remove, at the bottom, brings it back.
- With an AI model on, save a note on a message: the AI reads that one again, and only that one.
- After closing and reopening, it shows the last results with their date, then checks again without asking to sign in. The page doesn't jump when the check ends.

Filing and marking, for Fastmail and Gmail. Use messages that don't matter:

- Under File and mark mail in Settings, a read-only token and a sign-in for another account are refused. The right one is accepted, and your folders are listed with the right layout suggested.
- File a message into a folder by year and month: it leaves the inbox, is in the right folder and is still unread. A missing month folder is made once, inside the right year.
- Undo puts it back in the inbox. Do the same from the archive.
- Another folder works, and so does the one-click button on the sender's next message.
- Mark as read, then Undo: the mail service shows it as read, then as unread.
- Under Ads, press Trash on a message: it is in Trash in the mail service, and Undo at the bottom of the window puts it back in every folder it was in. In Gmail, look that it left the inbox and is under Trash, since that rests on a label.
- Under Found in Spam, press Move to Inbox: it is in the inbox and still unread. Undo puts it back in Spam.
- Move a message yourself, then file it in the app before checking mail again: the app refuses and says where it is.
- Press Mark as read on several messages quickly. All of them end up read.
- Turn off the network and file a message: it comes back with the reason.
- After Stop changes, Done is back, and File, Trash on messages and Move to Inbox are gone. Disconnect removes the second sign-in too.

New mail, for each service:

- After a check, the bottom left says "receiving new mail". Send yourself a message: it shows up without pressing anything, on the right page.
- Read, move and delete a message in the mail service: the app follows. For iCloud, a change outside the inbox may take 15 minutes.
- Check mail again takes seconds, and the counts stay the same.
- Mark a message as read in the app and wait until another arrives: Undo is still there and works.
- Keep the pointer moving over the list, or a dialog open, while a message arrives: nothing moves until you stop or close it.
- Close the window: the icon is in the menu bar or system tray, and the first time a notification says that the app is still running. Send a message from one of your contacts: a notification shows its sender and subject. An ad and mail in Spam bring none.
- Open the window from the icon, and by opening the app again. Quit from the icon and with Cmd+Q: no more notifications come.
- Let the computer sleep, then wake it: mail arrives again within a few minutes. The same after turning the network off and on.
- Turn off "Keep running when I close the window": the icon goes, and closing the window ends the app.
- Close the window with secrets shown on the Contacts page, and open it again: the page asks to check contacts anew.
- Disconnect an account right after a message arrives: nothing of it comes back after reopening.

Secrets in contacts, for each service. Make a contact for it, with a photo, a first and last name, two phone numbers and a long note that has `user: nora` and `PIN: 4821` on lines of their own. In Fastmail, also try a custom field:

- Without `op`, Check contacts lists it with all of its text and dots in place of the PIN, and says what to install. Show hidden text shows the PIN, and going to another page hides it again.
- Select a word, with the mouse and with the keyboard, and press Add selected text. It is added with a label. A selection that touches the dots takes all of what they hide.
- With `op`, 1Password asks for approval, and the vaults are listed. Declining gives a reason, and nothing is saved.
- After Save to 1Password, one item in that vault holds `nora` and `4821`. It is a Login, and its username is `nora`. Pressing Save again after a failed check doesn't make a second one.
- The box starts unticked, and Remove from contact does nothing until it is ticked. After it, the contact in the mail service is unchanged until Save.
- Edit the last name, the note and a phone number, then press Apply…. Each is shown before and after, and what isn't in 1Password has a warning. Cancel changes nothing.
- Delete the item in 1Password, then press Save: the app refuses. The contact is unchanged.
- Change the note in the mail service, then press Save: the app refuses and says to check again.
- Under Edit contacts, a read-only token and a sign-in for another account are refused.
- After Save, only what you changed is different. The photo, the other phone number and the rest of the note are as before, and the full name fits the new last name, also on a phone that syncs.
- After Stop changes, Apply… asks for permission again. Disconnect takes that account's contacts off the page.

With several accounts connected:

- Each message names the right account, and Open goes to that account.
- Ads and "Suggested filters" have a part for each account.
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
- During a check, its progress is in a bar across the bottom of the window, and the lists don't move. The bar stays while the AI reads, then goes away. It doesn't cover Settings or a message's buttons.
- With the network off, Check mail again turns the number beside Alerts red, and the page gives the reason.

After updating from a version that could only connect one account, once:

- The account is still connected. For Gmail, the first check is as fast as before.

In the live check's output:

- Most "Sender checks" passed, and few are unclear, untrusted or missing. Many unclear ones mean the result isn't in a header `read_auth` looks at. Many untrusted ones mean the service uses a name `read_auth` doesn't expect.
- "Act soon" lists few messages. Many mean that a phrase in `CRITICAL_PHRASES` or `CRITICAL_PAIRS` is too common.
- "Reasons in" shows how often each reason was given in each list. If one reason accounts for real mail in Scams, lower its weight in `phishing.rs`. The counts are safe to share.
- "Notice" lines say how many pictures were looked at for QR codes, and don't say that a list of scam sites is missing. If no picture from Fastmail is ever read, compare `downloadUrl` in its session with `trusted_for_downloads`.
- "Web address shape" matches the address bar when a message is open in the browser. Compare the lengths. Gmail's own page shows a longer id, so for Gmail only the Open test counts.

AI reading, once with each of the three choices:

- "Try it and save" reports the practice message. A wrong key, a wrong address and a file that isn't a model each give a reason, and nothing is saved.
- After saving, messages under Worth reading get summaries, those that need you are under "Needs you" in their own color (from your contacts, first in that group), and Stop reading works.
- Possible scams and "Looks like spam" have no AI summary.
- With a model file, close the app while it reads, and once end it from the system monitor (Activity Monitor on a Mac): no `llama-server` is left running. The monitor shows the app twice then, because a second copy watches the model. On Linux, end each of them once.
- With a remote service, Find models lists models with prices. Typing part of a name shortens the list, and picking one fills in the Model box.
- After a run, Settings shows its messages and cost. The next day, the cost for the day before is close to what the service's own page says.
- No AI removes every summary, and the `ai-*.json` files in the app's data folder are gone. The AI use in Settings stays.
- Show headers works on a message under Worth reading and on a possible scam, with AI reading off.

Topics, on each service:

- Most list mail under Ads and Suggested filters has a topic that fits. `topic_check` counts how much does, and with `--ai` how often a model agrees with the app's lists. Its counts are safe to share: `cargo run --manifest-path core/Cargo.toml --example topic_check -- <app data folder>`, and with `--ai` the service's key on standard input.
- Change topic, No topic and a topic of your own each count at once, stay after reopening, and Let the app decide undoes them.
- **Paste a search that has a whole website** into Fastmail and into Gmail. It finds mail from that website, also from a longer address such as `mail.example.com`, and nothing else. Neither service's help pages settle this.
- On icloud.com, look whether a rule can go by a whole website. The app assumes it can't.
- A rule for a topic under Worth reading, and one under Ads, list what they should. No order or bill moves to Ads.
- On the phone, a topic with three or more messages has its own section, Show all opens only that topic, and a list message shows its topic.

Rules, folders and topics from AI, with a remote service and with a model on the computer:

- With a remote service, the first press of Write rules, Suggest folders with AI or Sort senders with AI asks for a yes with a box to tick. Cancel sends nothing. After the yes, none of them asks again. Remove key and add it again: it asks again. A model on the computer never asks.
- Under Custom rules, ask for mail from a club that writes to you, for a shop's mail under Ads, and for something rules can't do, such as deleting old mail. The rules and the examples fit, and the last one is explained. Save, Edit and Dismiss work. Nothing is in the list of rules before Save.
- Under Suggested filters, after a new check, senders whose mail is mostly in one folder have that folder, with folders for years and months counted as the one they are in. Suggest folders with AI fills in others, Stop works, and the choices are still there after reopening.
- Sort senders with AI gives topics to senders that had none, Stop works, and the topics are marked as the AI's and still there after reopening.
- No AI and disconnecting the account remove the folders and topics that the AI chose.
- `folder_check` shows how often the model chooses the folder that a sender's mail is already in. Its counts are safe to share: `cargo run --manifest-path core/Cargo.toml --example folder_check -- <app data folder>`, with the service's key on standard input.

URLScan, once:

- With AI reading on, a doubtful message with links gets a result or "The AI thinks a check of this site would help", and the URLScan account shows no new scan.
- A wrong key is refused. With a real one, a check finishes and appears in the URLScan account as private.
- "Not phishing, remove scan" opens that scan's page, and the page has a Report button.

Gmail only:

- Cancelling a sign-in works, and connecting afterwards succeeds.
- A second scan is much faster than the first, and "Checking who you write to" is gone or brief.
- After writing to a sender listed under Ads, the next scan no longer lists them there.
- The `.json` files in `~/.local/share/app.mailtidy.desktop/` (on a Mac, `~/Library/Application Support/app.mailtidy.desktop/`) have mode 600. The account's own are gone after Disconnect, and all of them after the last one.

iCloud only:

- An address at another service is refused before anything is sent. The Apple Account's own password is refused with a reason that names app-specific passwords.
- "Open iCloud Mail" opens the mailbox, and the subject to look for is shown.
- An alias as the address: it either works or is refused with a reason that mentions the main address.
- File and mark mail in Settings asks for no second sign-in. After allowing it, the filing checks pass here too, a new folder shows on icloud.com, and a filed message is in its folder once and no longer in the inbox.
- File a message, check mail again, and then press Put back: it returns to the inbox. A message said not to be a scam stays that way after it was filed.
- After an hour without use, File still works at the first try.
- "Suggested filters" gives an address to copy, and its steps lead to a rule on icloud.com that does what is shown.
- In the live check, the sender checks are in the order `bimi`, `arc`, `dmarc`, `dkim-verifier`, `spf`, with `Received` after them, Folders names Inbox, Sent, Trash and Spam, and "Can file mail" says yes. Anything else means that `role` in `icloud.rs` or `read_icloud_auth` has to follow.

The phone app, on a phone with real accounts. Use messages that don't matter:

- Each service connects with the steps on the screen, and a wrong password gives a reason.
- After the first check, every message of the inbox is in one group, and the unread count at the mail service is the same.
- Archive, File, Trash, star and Mark as unread show at the mail service, and Undo takes each back. In Gmail, an archived message is in All Mail, and one in Trash can be put back.
- Without a connection, archive a message and close the app. Alerts counts one change, and it is made once the phone is online again.
- A newsletter shows no pictures until Show pictures, and is readable.
- A link shows its site before it opens. In a possible scam, no link reacts.
- An attachment opens, and Save puts it where you choose.
- With the largest account: how long the first check takes, and whether the lists scroll smoothly.
- Under AI reading in Settings, a wrong key gives a reason. With a right one, Find models lists models with prices, and Try it and save works.
- New mail then gets summaries, and what needs you is right below your contacts. Possible scams, "Looks like spam" and their messages have nothing from the AI. A message that was read before gets its summary when you open it.
- The next day, the cost under AI reading is close to what the service's own page says.
- Turn off deletes every summary.
- Turn the phone, use the largest text size, and try TalkBack on the inbox and on a message.
- Disconnect removes the account, and signing in again starts from nothing.

### Releasing a version

1. Set the version in `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `core/Cargo.toml`, then run `npm install --package-lock-only` and `cargo update -w` in `core/`, `src-tauri/` and `mobile/`. `node scripts/check-release.mjs tag v0.4.0` names what was missed.
2. Merge to `main`, then push a tag such as `v0.4.0` from there. [The workflow](../.github/workflows/release.yml) tests, waits for the owner's approval, first for the Mac and then for Linux, builds, and leaves a draft.
3. Install the draft's files and try them, by the list below. A draft reaches nobody.
4. Publish it as the latest release. Installed copies find it within a day. A prerelease is never offered to them.

A version that went wrong can't be taken back from computers that have it. Publish a higher one.

**The update key** was made with `tauri signer generate`. Its private half and password are secrets of the `release` environment on GitHub, with a copy in the owner's password manager. Without it, installed copies can never update again.

For each kind of file (`.dmg`, `.AppImage`, `.deb`, `.rpm`):

- It installs, opens the practice mailbox, and reads mail with a model file, which shows that the engine starts. Try Linux on the oldest system it should run on.
- From the version before, Check for updates finds the new one. Restart to update installs it and opens it once, and accounts and choices are still there.
- On a Mac and with the AppImage, quitting installs it too, without asking anything. With Install updates by itself turned off, quitting doesn't.
- With a `.deb` or `.rpm`, saying no to the password leaves the old version working, and the app says so.

## State on Android

Tested on 2026-12-26 in the emulator (Android 17, 16 KB pages), with invented mail in Dovecot. These passed: a wrong password, first check, groups, archive, move back, Trash and Undo, filing, search on the phone and at the service, a change made offline that outlived the app, opening an attachment, contacts, dark colors, and Disconnect, after which none of the mail was left in the app's files. A message with scripts, forms, frames and trackers caused no request to a server that logs them, and pictures were asked for only after Show pictures. A message with a megabyte of text opened and scrolled. For one with 20,000 nested tags, the app says that it can't show it safely.

AI reading was tried there with an invented service. It refused a wrong key, sent only mail that the rules allow, showed summaries and "Needs you", read an older message once it was opened, named a service that didn't answer under Alerts, and deleted everything when it was turned off. Fireworks was reached over HTTPS and refused a made-up key, so no real model has read mail for the phone yet. Updating over an older version kept the account.

The owner has connected a real account on a phone and sees its mail. None of the checks by hand has been reported yet.

Not tried: TalkBack, a tablet, a minified release build in use, and a large mailbox. In a test on a computer, sorting 10,000 messages into groups takes about 2 seconds, and each check sorts at least twice.

## State on Linux

Tested on Ubuntu 26.04, KDE on Wayland, NVIDIA, WebKitGTK 2.52.6.

| Check | Fastmail | Gmail |
| --- | --- | --- |
| Live check | Passed | Passed with `saved` |
| By hand: connect and scan | Passed | Passed |
| By hand: copy, reopen without signing in | Passed | Reopening passed; copy not run |
| By hand: cancel a sign-in | Does not apply | Not run |
| Faster second scan | Does not apply | Passed: under a minute, after about 12 for the first |
| Saved mail details have mode 600 | Passed | Passed |
| Disconnect | Passed | Passed |
| Sign-in carried over from a version with one account | Passed | Passed |
| Two accounts together | Passed | Passed |
| Open a message | Not run | Passed for Worth reading; Spam not tried |
| Automated mail under "Not sure" is about something important, not advertising | Not run | Not run in the app since the [TR-1](closed/tr-1.md) fix |
| Possible scams, "Looks like spam" | Counted; nobody has judged the messages | Counted; nobody has judged the messages |
| Done, Later, Undo and Put back | Passed | Passed |
| File, Mark as read | Not run | Not run |
| Mark a sender as known, Not a scam | Passed | Passed |
| Not spam | Nothing was listed | Nothing was listed |
| Act soon, Services you use | Not run | Not run |
| Sender checks | Mostly passes | Mostly passes |
| Found in Spam | Not judged | Nothing was listed |
| Read and unread mail unchanged | Passed | Passed |

With a real URLScan key, earlier scans are found and no new one is started. Starting a scan from the app has not been tried. A setup file with real accounts, with and without sign-ins, was opened in empty folders with a password store of their own; a second computer has not been tried. The lists of scam sites were compared with real mail on both services. Pictures were read in Gmail; in Fastmail there was none to read.

Most of these checks were made in an isolated copy of the app, driven by a script, with a debug build. There, drawing the lists again takes several seconds with a large mailbox. A release build of the same code takes under one.

iCloud Mail has only been read and changed in stand-ins and Dovecot, not in a real account.

The build, the core tests and the keyring test pass. With invented mail and no real account, the app opened dark without a white flash. Fastmail reports a read-only token as read-only, so the app's warning about tokens that can change mail is reliable for them.

If the window is blank or closes with "Error 71", start the app with `__NV_DISABLE_EXPLICIT_SYNC=1`, or failing that `WEBKIT_DISABLE_DMABUF_RENDERER=1`. These are [Tauri's suggestions](https://v2.tauri.app/develop/debug/linux-graphics/) for NVIDIA; the test machine starts without them.

## State on macOS

Tested on macOS 26.6 on Apple Silicon, without a real account. Nothing in the by-hand list has been done on a Mac yet.

| Check | Result |
| --- | --- |
| Core, script and keyring tests, and the two that download lists | Passed |
| `npm run build` makes an app and a disk image with a valid ad-hoc signature | Passed |
| The app opens with an empty home folder and Keychain, and shows the practice mailbox | Passed |
| The page in the Mac's WebKit with practice mail: light, dark and the smallest window | Passed |
| The built-in engine reads invented mail on the graphics card | Passed with a small model, through the AI benchmark and not the app |
| No `llama-server` is left after a normal end or a forced one | Passed, also through the benchmark |
| Updating a test build in Applications, with the free signature, by the button and by quitting | Passed, from a local server. Not yet from GitHub, or with saved sign-ins |
| A changed file, another key, an old version under a new number, no internet, updates turned off, and quitting during a download | Passed: the old version stayed and still worked |
| Installing on another Mac, past the block on unknown apps | Not run |

The engine needs macOS 13.3, and the app itself is set to open from 12.0. Neither has been tried on anything older than 26.6.

## State on Windows

The engine for Windows is downloaded and checked by the same script, but nobody has built or started the app there.
