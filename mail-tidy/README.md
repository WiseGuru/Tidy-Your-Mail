# Mail Tidy

A read-only app for Mac and Linux that looks at your Fastmail and Gmail accounts and suggests what to read, what could go, and which rules would help. It also points out possible scams, likely spam, and real mail that landed in Spam. This version cannot delete, move or send mail.

## Build it on an Apple Silicon MacBook

One-time setup:

```bash
xcode-select --install                                            # Apple's command line tools
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh    # Rust
# Node.js LTS: installer at https://nodejs.org
```

Open a new Terminal window, then from this folder:

```bash
npm install
npm test          # mail logic tests
npm run dev       # run it now
npm run build     # make the app and disk image
```

The disk image is written to `src-tauri/target/release/bundle/dmg/`.

## Install it on another Mac

It has a free ad-hoc signature, so macOS blocks each new version once. Try to open it, then go to System Settings > Privacy & Security, click Open Anyway and enter the Mac password. After an update, macOS may also ask again before letting it read the saved token.

With an Apple Developer membership, set `APPLE_SIGNING_IDENTITY` and the notarization variables described in Tauri's macOS signing guide, and remove `"signingIdentity": "-"` from `src-tauri/tauri.conf.json`.

## Build it on Linux

Install Rust and Node as above, plus these (Debian or Ubuntu names; Tauri's prerequisites page lists other distributions):

```bash
sudo apt install build-essential curl wget file libwebkit2gtk-4.1-dev librsvg2-dev \
  libssl-dev libdbus-1-dev libxdo-dev libayatana-appindicator3-dev
npm install
npm run dev
npm run build -- --bundles deb      # or rpm, or appimage
```

Sign-ins are saved in the desktop keyring, so GNOME Keyring or KWallet must be running.

To work on the dashboard alone, open `ui/index.html` in any browser. It uses made-up mail.

## Check a real account from the terminal

This reads the newest 100 messages, Trash, Spam and who you write to, and the text of the messages it checks for scams. It prints counts only, with how often each reason was given. It saves nothing, so it doesn't affect a sign-in made in the app.

Fastmail, with a read-only JMAP token that includes Email and Contacts. The token isn't shown as you paste it:

```bash
read -rsp "Fastmail token: " T; echo
printf %s "$T" | cargo run --manifest-path core/Cargo.toml --example live_check fastmail; unset T
```

Gmail, with the client file described in the next section. A full Trash can take several minutes:

```bash
cargo run --manifest-path core/Cargo.toml --example live_check gmail ~/path/to/client.json
```

## Connect Gmail with your own Google Cloud project

A project set up for another mail app, such as Penguin Mail, works. Make a separate client in it:

1. Check that the Gmail API and People API are turned on.
2. Under Google Auth Platform, Data Access, add `gmail.readonly` and `contacts.readonly`.
3. Under Audience, if the project is in Testing, add the Gmail address as a test user.
4. Under Clients, create one with the type Desktop app, and download its JSON file.
5. In Mail Tidy, choose Connect your mail, then Gmail, and pick that file.

Good to know:

- Google's page shows the project's app name, so it may say Penguin Mail.
- If the project's audience is in Testing, Google ends the sign-in after seven days.
- Removing the app's access in your Google Account signs out every app that uses the same project. Disconnect in Mail Tidy only removes the sign-in from this computer.
- Google limits reading to about 250 messages a minute at the pace this app uses. Reading a message's text costs three times as much, so checking 300 messages for scams takes about four minutes. What was read is remembered in a private file so later checks are quick, and a stopped scan picks up where it left off.
- Once the app is connected, delete the downloaded JSON file or keep it somewhere private.

## Several accounts and Settings

To connect another account, open Settings and choose Add an account.

- **Messages from all accounts share one list**, and each says which account it is in. "Could go" and "Keep it tidy" are split by account, because rules are made inside each mail service.
- **People you know count everywhere.** Someone in one account's contacts, someone you wrote to from it, or a sender you marked as known is also known in the others. What you usually delete is worked out for each account alone.
- **The app opens with what the last check found**, says when that was, and then checks each account in turn. A message may have been read, moved or deleted since.
- **If one account can't be checked**, the reason is shown beside its address and the others still are. To fix a sign-in that has ended, choose Sign in again. Its saved mail details are kept.
- While mail is being checked, accounts can't be added or disconnected.

Settings also has:

| Setting | What it does |
| --- | --- |
| How much mail to read | For each account, from the next check on. For Gmail, choosing fewer messages forgets the details saved about the rest, so choosing more later takes time again |
| Colors | Match the computer, Light or Dark |
| URLScan key | Add, replace or remove it. The key is never shown |
| Trash and Keep marks | Clear all of them |

## Check a link with URLScan

If a suspicious message links to a site the app can't vouch for, you can ask [URLScan.io](https://urlscan.io) about it. This needs your own URLScan account and API key. The app asks for the key the first time and keeps it with your sign-ins. You can change it in Settings.

- **It asks every time** and shows the exact address first. Only the site's address is sent, such as `https://shop.example/`, never the rest of the link or the message.
- URLScan learns that address. If it has no scan from the last 30 days, it opens the site to look at it, and the site may notice.
- The app asks for a private scan, and doesn't start one if your account has none left that day.
- **"Nothing wrong" doesn't mean safe.** Scam pages can hide from scanners, and only the site's front page is checked.
- **Not phishing, remove scan** opens your scan at URLScan. Click Report there to ask for its removal. URLScan doesn't let apps delete scans.

## How it is put together

| Folder | What it does |
| --- | --- |
| `core/` | Reads Fastmail (`jmap.rs`) or Gmail (`gmail.rs`, `google.rs`), applies the protections, looks for scams (`phishing.rs`, with well-known names in `companies.rs`), makes suggestions for each account (`analyze.rs`), keeps what you marked (`marks.rs`, `review.rs`), saves and combines the accounts (`accounts.rs`, `overview.rs`), and asks URLScan (`urlscan.rs`). No interface. |
| `src-tauri/` | The app window, opening messages in the browser, and the sign-ins and URLScan key in the Keychain or desktop keyring. |
| `ui/` | The dashboard: plain HTML, CSS and JavaScript with no build step. |

## Review your mail

"Read these" opens first. It lists recent unread mail that may be real, one line for each message, with the chosen one beside the list. The Up and Down keys move through it.

- **At the top** is how many messages wait, how old the oldest is and what they may be about. The app works this out with fixed rules. Press a button there to see only one group, or one account.
- **People you know** comes first, then **Found in Spam**, then **Not sure**. [How it decides](#how-it-decides) says what goes where.
- **Done** takes a message off the list. **Later** hides it until tomorrow. The next message takes its place, and Undo brings the last one back.
- **Done and Later** lists what you cleared, with a button to put each one back.

Done and Later are saved on this computer and change only this app's list. The message stays where it is in Fastmail or Gmail, and stays unread there until you open it. If the app later finds signs of a scam in a message you cleared, it still shows it under "Possible scams".

Each account shows up to 200 messages in each group. When there are more, the app says so, and clearing some brings up the rest.

## Colors, Trash and Keep

| Color | On mail to read | Under "Could go" |
| --- | --- | --- |
| Green | Looks real: from someone you know, or real mail found in Spam | You marked it Keep |
| Yellow | Not sure: look at it carefully | Not sure: you delete it sometimes, or there's just a lot of it. Also mail that looks like spam |
| Red | Possible scam, on a page of its own | Likely trash: you usually delete it, or you marked it Trash |

Under "Could go", mark each sender Trash or Keep. To mark several at once, tick their boxes, or Select all, and use the buttons in the bar at the top. Click a sender's marked button again to clear it. These marks are saved on this computer and decide which rules are suggested. They don't delete or move any mail.

## How it decides

- It compares each sender's mail in Trash with what was kept, starting from about where Trash begins. Opening an email counts for nothing.
- 60% or more deleted is "usually", 30% or more is "sometimes". Any other list with 20 or more older emails is asked about, not recommended.
- With fewer than 10 messages in Trash it says so instead of guessing.
- It can't tell who deleted something, so a Fastmail rule or another mail app that moves mail to Trash looks the same as her.
- Only mailing list mail can be suggested for deletion.

The thresholds are at the top of `core/src/analyze.rs`.

**What counts as mailing list mail.** The app decides this itself and doesn't use Gmail's categories. Mail counts if the sender marked it as list mail, or if it has at least two of these signs:

- The address has sent three or more messages.
- The address is a role, such as `info@`, `noreply@` or `auto-reply@`.
- The same company also sends marked list mail.
- It comes from a mailing host, such as `email.shop.example`.
- The preview is padded with invisible characters.

Mail from personal providers such as gmail.com never counts unless it is marked. Neither does an unmarked message from an address that usually marks its mail, because that is more likely a receipt or an answer.

**Not sure.** Unread mail from people the app doesn't recognize. Mail that may be personal comes first. Mailing list mail is there only if its subject mentions something like a bill, an order or an account. If the mail service confirmed the sender's address, the message says so; that doesn't prove it's safe, because scammers can have real addresses too.

**Marking a sender as known.** Under "Not sure" and "Looks like spam", Mark as known treats a sender like one of your contacts: their mail is listed with people you know, and is never suggested for deletion. It covers that exact address, not the whole company. If nothing confirms that a message really came from a sender you marked, it stays under "Not sure" with a warning that someone could be using their address. Remove a mark at the bottom of "Possible scams".

**Not a scam.** If you're sure a message under "Possible scams" is real, press Not a scam. It moves to "Not sure", or to people you know, with a button to undo it. If the mail service confirmed the address, later mail from it isn't doubted for things real companies do too, such as urgent wording. The app still warns you if it asks for money or a password, or sends a program. If the address wasn't confirmed, only that one message is cleared, because someone could be using the address.

**Not spam.** Press Not spam under "Looks like spam", and that address is never listed there again. Its mail is still checked for scams.

These marks count in every account and take effect right away. They change only this app's lists: nothing moves in Fastmail or Gmail, and nobody is told. Remove one at the bottom of "Possible scams" or "Could go".

**Possible scams.** Fixed rules look for signs in unread mail, and each sign found is shown as a reason. One strong sign or two weaker ones list the message under "Possible scams". A single weaker sign is added to the reasons of a message that was already listed.

| Strong signs | Weaker signs |
| --- | --- |
| The address of someone you know, a well-known company or an agency, when the mail service's own check failed | Any other address that failed the check |
| The name of someone you know, on an address you don't, unless the mail service confirmed it's from the same company | Answers going to a different address |
| The name of a well-known company or a federal agency such as Social Security, on an address that isn't theirs | Urgent wording about an account |
| An address almost the same as a known one | A charge, with a phone number to call about it |
| A link to a site whose name imitates a well-known company, such as `paypal-secure.example` | |
| A charge or renewal from a company such as McAfee or Norton, sent from a personal address such as gmail.com | |
| An address or link that a well-known company once used but has given up | |
| A Google security notice that links to a Google Sites page, which anyone can make | |
| A request for gift cards, Bitcoin, a wire or new bank details, even from someone you know | A web page, SVG picture or Office file with macros attached |
| A box for typing a password inside the message | A shortened link |
| An attachment that can run a program | Hidden characters or wording aimed at AI assistants |
| A link that shows one site but opens another | A web address that can disguise where it goes |

Real mail shows some of these too, so a few count for less:

- **Newsletters** count clicks through other sites. A confirmed sender's link that shows its own site is no sign, and other mismatched links in confirmed list mail are a weaker one. So are those in confirmed mail from people you know, and links rewritten by a work mail system.
- **Short links that belong to one company** aren't counted as shortened links, and may show that company's site. The app knows those of Google (such as `c.gle`), Microsoft (`aka.ms`), Amazon (`amzn.to`), Meta (`fb.me`) and Apple (`apple.co`). They don't make a message trusted, because scams have used them too. LinkedIn's `lnkd.in` and X's `t.co` can open any site, so they count as shortened links.
- **Companies you have a history with** aren't doubted for their name, urgent wording, reply address or short links. That takes three or more confirmed messages you opened and kept, the oldest at least 30 days old.

Government agencies are recognized by their `.gov` address. About 40 companies, mostly banks, shops, delivery services and online accounts, are recognized from a list in `core/src/companies.rs`; a company that isn't on it gets no such check.

Signs aren't proof, and a message without any isn't proven safe.

**Looks like spam.** Unread mailing list mail from the last 30 days, from a sender you have no history with, that shows at least two of these signs:

- Your mail service couldn't confirm the sender.
- It is marked as list mail but has no standard way to unsubscribe.
- The first mail from that sender came in the last month.
- Answers go to a different address.
- It offers a prize or something too good to be true.

Mail from government addresses, mail that mentions something like a bill or an appointment, and possible scams are never listed here.

**Found in Spam.** A message is listed only if the mail service confirmed the sender's address, the app has read its text and found no sign of a scam, and you know the sender or have kept more of their mail than you deleted. An important-sounding subject doesn't count, because scams have those too.

## Things that must stay true

- `core/src/jmap.rs` refuses any request not listed in `READ_METHODS`, and only sends the token to Fastmail over HTTPS.
- `core/src/gmail.rs` only sends GET requests to Gmail, and the sign-in only asks for read-only permissions.
- The dashboard can save or remove a sign-in or URLScan key, but cannot read it back.
- The dashboard can only open, check or mark something from the lists it was last given, and can only name an account that is connected. It never supplies an address.
- Mail text goes on the page with `textContent`, never as HTML.
- Protections in `core/src/analyze.rs` run before any suggestion is made.

It reads sender, subject, date, a short preview, the mail service's sender check and a few flags, plus your contacts' addresses and who you've written to. It saves these on this computer for each account, with what it found in the texts it read, so it can show them before the next check. For Gmail this also makes later checks faster. It also saves what you mark as known, not a scam or not spam, and which messages you marked Done or Later. Disconnecting an account deletes what was saved from it, and disconnecting the last one also deletes these marks and the URLScan key. Nothing goes anywhere except between this computer and the mail service, with two exceptions:

- **The text of recent unread messages is read**, and of mail in Spam that may be real, at most 300 in each check. The app says when it did. It keeps the names of the sites they link to and a yes or no for each scam sign, and drops the text. It looks at the names of attachments but never downloads them.
- **A site's address goes to URLScan** when you agree to check it.

No AI reads your mail.
