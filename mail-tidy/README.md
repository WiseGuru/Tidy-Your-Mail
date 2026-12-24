# Mail Tidy

A read-only app for Mac and Linux that looks at a Fastmail or Gmail account and suggests what to read, what could go, and which rules would help. It also points out possible scams, and real mail that landed in Spam. This version cannot delete, move or send mail.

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

This reads the newest 100 messages, Trash, Spam and who you write to, and the text of any message that looks suspicious. It prints counts only. It saves nothing, so it doesn't affect a sign-in made in the app.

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
- Google limits reading to about 250 messages a minute at the pace this app uses. Headers are kept in a private file so later checks are quick, and a stopped scan picks up where it left off.
- Once the app is connected, delete the downloaded JSON file or keep it somewhere private.

## Check a link with URLScan

If a suspicious message links to a site the app can't vouch for, you can ask [URLScan.io](https://urlscan.io) about it. This needs your own URLScan account and API key. The app asks for the key the first time and keeps it with your sign-in.

- **It asks every time** and shows the exact address first. Only the site's address is sent, such as `https://shop.example/`, never the rest of the link or the message.
- URLScan learns that address. If it has no scan from the last 30 days, it opens the site to look at it, and the site may notice.
- The app asks for a private scan, and doesn't start one if your account has none left that day.
- **"Nothing wrong" doesn't mean safe.** Scam pages can hide from scanners, and only the site's front page is checked.
- **Not phishing, remove scan** opens your scan at URLScan. Click Report there to ask for its removal. URLScan doesn't let apps delete scans.

## How it is put together

| Folder | What it does |
| --- | --- |
| `core/` | Reads Fastmail (`jmap.rs`) or Gmail (`gmail.rs`, `google.rs`), applies the protections, looks for scams (`phishing.rs`), makes suggestions, and asks URLScan (`urlscan.rs`). No interface. |
| `src-tauri/` | The app window, opening messages in the browser, and the sign-in and URLScan key in the Keychain or desktop keyring. |
| `ui/` | The dashboard: plain HTML, CSS and JavaScript with no build step. |

## How it decides

- It compares each sender's mail in Trash with what was kept, starting from about where Trash begins. Opening an email counts for nothing.
- 60% or more deleted is "usually", 30% or more is "sometimes". Any other list with 20 or more older emails is asked about, not recommended.
- With fewer than 10 messages in Trash it says so instead of guessing.
- It can't tell who deleted something, so a Fastmail rule or another mail app that moves mail to Trash looks the same as her.
- Only mailing list mail can be suggested for deletion.

The thresholds are at the top of `core/src/analyze.rs`.

**What counts as mailing list mail.** The app decides this itself and doesn't use Gmail's categories. Mail counts if the sender marked it as list mail, or if it has at least two of these signs:

- The address has sent three or more messages.
- The address is a role, such as `info@` or `noreply@`.
- The same company also sends marked list mail.
- It comes from a mailing host, such as `email.shop.example`.
- The preview is padded with invisible characters.

Mail from personal providers such as gmail.com never counts unless it is marked. Neither does an unmarked message from an address that usually marks its mail, because that is more likely a receipt or an answer.

**Look at these carefully.** Unread mail from people the app doesn't recognize. Mail that may be personal comes first. Mailing list mail is there only if its subject mentions something like a bill, an order or an account. Each sender appears once, with their other messages under it.

**Possible scams.** Fixed rules look for signs in unread mail, and each sign found is shown as a reason:

- Strong signs: a known address that failed the mail service's own check, a known person's name on an unknown address, an address almost the same as a known one, or a link that shows one site but opens another.
- Weaker signs: a stranger's address that failed the check, answers going to a different address, urgent wording about an account, hidden characters or wording aimed at AI assistants, or a web address that can disguise where it goes.
- One strong sign or two weaker ones list the message under "Possible scams". A single weaker sign is added to the reasons of a message that was already listed.
- Signs aren't proof, and a message without any isn't proven safe.

**Found in Spam.** A message is listed only if the mail service confirmed the sender's address, it has no sign of a scam, and you know the sender or have kept more of their mail than you deleted. An important-sounding subject doesn't count, because scams have those too.

## Things that must stay true

- `core/src/jmap.rs` refuses any request not listed in `READ_METHODS`, and only sends the token to Fastmail over HTTPS.
- `core/src/gmail.rs` only sends GET requests to Gmail, and the sign-in only asks for read-only permissions.
- The dashboard can save or remove a sign-in or URLScan key, but cannot read it back.
- The dashboard can only open or check something from the last report. It never supplies an address.
- Mail text goes on the page with `textContent`, never as HTML.
- Protections in `core/src/analyze.rs` run before any suggestion is made.

It reads sender, subject, date, a short preview, the mail service's sender check and a few flags, plus your contacts' addresses and who you've written to. Nothing goes anywhere except between this computer and the mail service, with two exceptions:

- **The text of suspicious messages is read**, at most 25 in each check. The app says when it did. It keeps the names of the sites they link to and whether the wording is aimed at AI assistants, only until it closes, and drops the text.
- **A site's address goes to URLScan** when you agree to check it.

No AI reads your mail.
