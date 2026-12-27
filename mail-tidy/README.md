# Mail Tidy

An app for Mac and Linux that looks at your Fastmail, Gmail and iCloud Mail accounts and suggests what to read, what could go, and which rules would help. It also points out possible scams, likely spam, and real mail that landed in Spam. It only reads your mail, unless you [let it file messages and mark them as read](#file-and-mark-mail). It never deletes or sends mail.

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

It has a free ad-hoc signature, so macOS blocks each copy you download or bring over once. Try to open it, then go to System Settings > Privacy & Security, click Open Anyway and enter the Mac password. After an update, macOS may also ask again before letting it read the saved sign-ins.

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

This reads the newest 100 messages, Trash, Spam and who you write to, and the text of the messages it checks for scams. It prints counts only, with how often each reason was given. It also downloads the two lists of scam sites. It saves nothing, so it doesn't affect a sign-in made in the app.

Fastmail, with a read-only JMAP token that includes Email and Contacts. The token isn't shown as you paste it:

```bash
printf "Fastmail token: "; read -rs T; echo
printf %s "$T" | cargo run --manifest-path core/Cargo.toml --example live_check fastmail; unset T
```

Gmail, with the client file described in the next section. A full Trash can take several minutes:

```bash
cargo run --manifest-path core/Cargo.toml --example live_check gmail ~/path/to/client.json
```

iCloud Mail, with your address and an [app-specific password](#connect-icloud-mail). The password isn't shown as you paste it. This also prints how iCloud's server works, which the app relies on but Apple doesn't describe:

```bash
read -rsp "App-specific password: " P; echo
printf %s "$P" | cargo run --manifest-path core/Cargo.toml --example live_check icloud you@icloud.com; unset P
```

To see the same kind of counts for everything the app itself read at its last check, give it the app's data folder. It needs no sign-in, contacts no service and changes nothing. On Linux:

```bash
cargo run --manifest-path core/Cargo.toml --example live_check saved ~/.local/share/app.mailtidy.desktop
```

To see how many secrets the app would find in your contacts, use `contact_check` in place of `live_check`. It prints how many of each kind there are and where, never the contact or the secret, and it changes nothing:

```bash
printf "Fastmail token: "; read -rs T; echo
printf %s "$T" | cargo run --manifest-path core/Cargo.toml --features contact-secrets --example contact_check fastmail; unset T
```

For the others, end the command with `contact_check gmail ~/path/to/client.json` or `contact_check icloud you@icloud.com`.

## Connect Gmail with your own Google Cloud project

A project set up for another mail app, such as Penguin Mail, works. Make a separate client in it:

1. Check that the Gmail API and People API are turned on.
2. Under Google Auth Platform, Data Access, add `gmail.readonly` and `contacts.readonly`. To file mail from the app, add `gmail.modify` too, and to [take secrets out of contacts](#move-secrets-out-of-contacts), add `contacts`.
3. Under Audience, if the project is in Testing, add the Gmail address as a test user.
4. Under Clients, create one with the type Desktop app, and download its JSON file.
5. In Mail Tidy, choose Connect your mail, then Gmail, and pick that file.

Good to know:

- Google's page shows the project's app name, so it may say Penguin Mail.
- If the project's audience is in Testing, Google ends the sign-in after seven days.
- Removing the app's access in your Google Account signs out every app that uses the same project. Disconnect in Mail Tidy only removes the sign-in from this computer.
- Google limits reading to about 250 messages a minute at the pace this app uses. Reading a message's text costs three times as much, so checking 300 messages for scams takes about four minutes. What was read is remembered in a private file so later checks are quick, and a stopped scan picks up where it left off.
- Once the app is connected, delete the downloaded JSON file or keep it somewhere private.

## Connect iCloud Mail

1. Go to [account.apple.com](https://account.apple.com) and sign in. Your Apple Account needs two-factor authentication.
2. Under Sign-In and Security, open App-Specific Passwords, and generate one for Mail Tidy.
3. In Mail Tidy, choose Connect your mail, then iCloud Mail. Type your iCloud Mail address and paste the password.

Good to know:

- **The password allows more than reading.** Apple has no read-only sign-in, so whoever has this password can also change, delete and send mail, and change your contacts. Mail Tidy only reads, unless you let it [file mail and mark it as read](#file-and-mark-mail) or [take secrets out of contacts](#move-secrets-out-of-contacts). To end the password, press Remove next to it in your Apple Account.
- **A new password for your Apple Account ends it too.** Then make a new app-specific one, and choose Sign in again in Settings.
- **Open iCloud Mail opens your mailbox, not the message.** No address that opens a single message is known, so the app tells you the subject to look for.
- **With a domain of your own in iCloud,** type your address that ends in icloud.com, me.com or mac.com. If you have several of those, type your main one, not an alias.
- **An Apple Account from work or school** has no iCloud Mail, so it can't be connected.
- **If you move a message to another folder yourself,** the app sees it as a new one. If you had pressed Done or Later on it, or flagged it, do that again.

## Several accounts and Settings

To connect another account, open Settings and choose Add an account.

- **Messages from all accounts share one list**, and each says which account it is in. Ads and Suggested filters are split by account, because filters are made inside each mail service.
- **People you know count everywhere.** Someone in one account's contacts, someone you wrote to from it, or a sender you marked as known is also known in the others. What you usually delete is worked out for each account alone.
- **The app opens with what it last found**, says when that was, and then checks each account in turn. From then on it [receives new mail](#receive-new-mail) by itself.
- **If one account can't be checked**, the reason is shown under Alerts beside its address, and the others still are. To fix a sign-in that has ended, choose Sign in again. Its saved mail details are kept.
- While mail is being checked, accounts can't be added or disconnected.

Settings also has:

| Setting | What it does |
| --- | --- |
| How much mail to read | For each account, from the next check on. For Gmail, choosing fewer messages forgets the details saved about the rest, so choosing more later takes time again |
| New mail | [Keep running](#receive-new-mail) when the window is closed, and notify you about important mail. Both are on |
| File and mark mail | For each account, [let the app change mail](#file-and-mark-mail) and choose the folders you file into |
| Edit contacts | For each account, let the app [change contacts](#move-secrets-out-of-contacts) |
| Colors | Match the computer, Light or Dark |
| Text size | From 70% to 140%. In a very small window, text is shown smaller than chosen so that it fits |
| AI reading | [Have an AI model help](#let-an-ai-model-help) with the mail under Worth reading and Review, and choose which one |
| URLScan key | Add, replace or remove it. The key is never shown |
| Updates | The version you have, whether the app [updates itself](#updates), and Check for updates |
| Move to another computer | [Save your setup in a file](#use-the-same-setup-on-another-computer), or open one |
| Trash and Keep marks | Clear all of them |

## Updates

A copy from the [releases on GitHub](https://github.com/WiseGuru/Tidy-Your-Mail/releases/latest) updates itself. It looks for a new version when it starts and then once a day, downloads it, and shows Restart to update.

- **On a Mac, or as an AppImage,** it also installs when you quit. If only an administrator can replace the app, it waits for the button.
- **From a `.deb` or `.rpm`,** it waits for the button, because Linux asks for your password.
- **It installs only what the owner signed.** A changed or older version is refused.
- **To decide yourself,** turn off Install updates by itself in Settings, under Updates. The app then looks only when you press Check for updates.

If an update doesn't install, the version you have still works. Get the new one from the download page, which Settings opens.

## Use the same setup on another computer

In Settings, under Move to another computer, choose Save setup. Then choose Open setup in Mail Tidy on the other computer. The file has your accounts' addresses, everything you marked, flagged or cleared, your custom rules, your [topics](#topics), the folders you file into, and your colors, text size and reading limits. It never holds any mail.

- **A password protects the file.** It needs at least 12 characters, and it can't be reset.
- **Sign-ins and keys are left out unless you tick the box.** Without them, you sign in to each account again. With them, anyone who has the file and its password can read your mail. They can also change it if you allowed [filing](#file-and-mark-mail) in Fastmail or Gmail, and in [iCloud](#connect-icloud-mail) always. Delete the file once you've used it.
- **Opening a file only adds.** What you already chose on that computer stays. You see what is in the file first.
- **Each sign-in is tried before it is saved**, so the computer has to be online. If one doesn't work, the app says so, and you can sign in again.
- **Only open a file you saved yourself.** Someone else's could mark their own address as known.
- **The two computers don't stay in step.** To bring over newer marks, save and open a file again.
- An AI model file or your own AI server has to be set up on each computer. A remote AI service comes along with the sign-ins, and you're asked again before any mail goes to it.

## Check a link with URLScan

If a suspicious message links to a site the app can't vouch for, you can ask [URLScan.io](https://urlscan.io) about it. This needs your own URLScan account and API key. The app asks for the key the first time and keeps it with your sign-ins. You can change it in Settings.

- **It asks before every new scan** and shows the exact address first. Only the site's address is sent, such as `https://shop.example/`, never the rest of the link or the message.
- URLScan learns that address. If it has no scan from the last 30 days, it opens the site to look at it, and the site may notice.
- The app asks for a private scan, and doesn't start one if your account has none left that day.
- **Results stay with the message.** If URLScan calls a site malicious, the message says so and is never shown as looking real.
- **"Nothing wrong" doesn't mean safe.** Scam pages can hide from scanners, and only the site's front page is checked.
- **Not phishing, remove scan** opens your scan at URLScan. Click Report there to ask for its removal. URLScan doesn't let apps delete scans.

## Let an AI model help

An AI model can read the messages under Worth reading and Review and add to each one:

- a one-line summary
- what kind of message it is, and whether it needs you. Those that do go in a group of their own, above other mail on the same page
- a folder to file it in, if you [set up folders](#file-and-mark-mail). You still press the button
- a caution, if something about it looks wrong, or if it has instructions for AI assistants in it

This is off until you choose a model in Settings, under AI reading:

| Who reads | What you need | Where your mail goes |
| --- | --- | --- |
| A model file on this computer | A GGUF file. The app runs it while it reads, then stops it | Nowhere |
| My own server | The address of Ollama, llama.cpp or another server that works like OpenAI's | To that server |
| A remote service | An account and API key at Fireworks, Claude or another that works like OpenAI's | To that company, over an encrypted connection |

The app tries the model on a practice message, and saves your choice only if that works. A model file runs on the graphics card if it can, and otherwise on the processor, which is much slower. Get model files from a source you trust. On an Intel Mac, or one with a macOS older than 13.3, only the other two choices work.

**Which model to choose.** Of 24 models [compared](../docs/AI_BENCHMARK.md), these did best for what they need:

- **On this computer: Gemma 4 12B**, a 6.7 GB file ([`gemma-4-12B-it-qat-UD-Q4_K_XL.gguf`](https://huggingface.co/unsloth/gemma-4-12B-it-qat-GGUF)). Smaller models raise many more false alarms or miss messages that need you. It suits a computer with a graphics card: without one, a short message can take half a minute.
- **As a remote service: GLM 5.3 Flash** at Fireworks, which the app fills in for you. It cost about $0.37 for 1,000 messages.

**To choose another model,** press Find models. The app gets the service's list and current prices, and shows about what 1,000 messages cost with each model. The recommended model and those that did well in the comparison come first, then the cheapest. Type part of a name to shorten the list, or a whole name to use a model that isn't in it. Prices are known for most models at Fireworks and Claude. For other services and your own server, the list has names only.

**What it costs.** Settings shows how many messages the AI read in the last run, today and this month, and about what that cost. The cost is an estimate from public prices, and the bill from the service is what counts. It includes the practice message and answers that couldn't be used, because services charge for those too.

What to know about AI reading:

- **It reads whole messages:** the text, the names of attachments and all headers, except long signatures. It is also told what the app knows about the sender, such as whether the address was confirmed, whether you know them, and who first sent mail that came through Apple's Hide My Email, and your notes and which mail you called real. The app doesn't save the text.
- **It reads each message once**, and again if you change what you say about it or a site it links to turns out to be malicious. It does so after mail is checked or [arrives](#receive-new-mail), at most 300 at a time and the newest first. Stop is at the bottom left.
- **It only suggests.** The app's own rules still decide what is a possible scam and what may be deleted. The AI can add a caution to a message, but never take a warning away.
- **It never sees** possible scams, likely spam, mail you flagged as either, or mail in which the app itself notices instructions for AI assistants.
- **It can only answer.** It can't open links, buy, send or change anything, whatever an email tells it, because the app gives it no way to. If you use your own server, connect the app to a plain model, not to an assistant that can act by itself.
- **It can ask URLScan about a site** if you added a [URLScan key](#check-a-link-with-urlscan). For a doubtful message, the model may pick one of the sites it links to, and the app looks for a scan from the last 30 days. That never opens the site, but URLScan learns its name. If there is no scan, the message says that a check would help, and you decide.
- **It can be wrong, and a sender can try to fool it.** Open a message before you act on its summary.

Choosing No AI deletes everything it wrote, except rules you saved. The totals of what you used stay until you disconnect your last account. Remove key in Settings also makes the app ask again before it sends mail, or anything else about it, to that service.

### Rules, folders and topics from AI

The same model can also [write custom rules](#custom-rules) from your description, choose [folders for suggested filters](#suggested-filters), and [sort senders by topic](#topics). It does each only when you press the button.

For that it is told about your mail as a whole: the names and addresses of senders, how many messages each sent and how many you deleted, a few subjects, the names of your folders and topics, and your description. It never gets the text of a message for this. Mail in Spam, possible scams, likely spam, mail from unconfirmed addresses and mail aimed at AI assistants are left out, as far as the app can tell.

Your yes to AI reading doesn't cover this. Before it goes to a remote service, the app asks once, with a box to tick. A model on this computer or your home network needs no yes.


**Show headers**, on every message, lists all of its headers. This works without an AI model.

## How it is put together

| Folder | What it does |
| --- | --- |
| `core/` | Reads Fastmail (`jmap.rs`), Gmail (`gmail.rs`, `google.rs`) or iCloud (`icloud.rs`, with `imap.rs` for mail and `carddav.rs` for contacts), applies the protections, reads what changed since the last check (`update.rs`) when the mail service says that something did (`waiting.rs`), chooses what is worth a notification (`arrivals.rs`), looks for scams (`phishing.rs`, with well-known names in `companies.rs`, lists of scam sites in `bad_sites.rs` and QR codes in `qr.rs`), makes suggestions for each account (`analyze.rs`), keeps what you marked, flagged and cleared (`marks.rs`, `flags.rs`, `review.rs`) and your rules (`custom_rules.rs`), sorts senders by topic (`themes.rs`), finds secrets in contacts and moves them to 1Password (`contacts/`), files mail (`filing.rs`) and keeps track of what it moved (`moved.rs`), saves and combines the accounts (`accounts.rs`, `overview.rs`), moves the setup to another computer (`setup.rs`), asks URLScan (`urlscan.rs`), reads one whole message (`source.rs`), and has an AI model read it (`ai/`). No interface. |
| `src-tauri/` | The app window and its icon in the menu bar or system tray (`window.rs`), receiving mail in the background (`live.rs`), new versions of the app (`app_update.rs`), opening messages in the browser, the setup for AI reading, and the sign-ins and keys in the Keychain or desktop keyring. `engine/` holds llama.cpp's server, which `scripts/get-engine.mjs` downloads before each build. |
| `ui/` | The dashboard: plain HTML, CSS and JavaScript with no build step. |
| `mobile/`, `android/` | The Android app, which is being built and tested: see [its plan](../docs/android-plan.md). |
| `bench/` | Invented mail and the scoring to [compare AI models](../docs/AI_BENCHMARK.md). |

## Find your way around

The bar on the left has these pages, and how many things each one lists:

| Page | What it lists |
| --- | --- |
| Read > Worth reading | Unread mail from people and companies you know, alerts, real mail found in Spam, and [what you always want to see](#how-it-decides) |
| Delete > Ads | Senders whose mail [could go](#colors-trash-and-keep), [new list mail](#how-it-decides), and mail that looks like spam |
| Delete > Scams | [Possible scams](#how-it-decides) |
| Review | Mail the app isn't sure about, and mail from [unverified](#how-it-decides) senders |
| Tools | [Suggested filters](#suggested-filters) that would keep new mail tidy, [your custom rules](#custom-rules), secrets in your contacts, and Alerts |

These are pages in the app, not folders in your mail service. If you [allow it](#file-and-mark-mail), a button moves a message under Ads to Trash. The app never deletes mail for good.

At the bottom of the bar are the connected accounts, whether they are [receiving new mail](#receive-new-mail) or when they were last checked, Check mail again and Settings. While mail is being checked, or the AI is reading it, a bar across the bottom of the window shows how far it is. It goes away when that is done.

**Alerts** has what to know about the checks themselves: an account that couldn't be checked or isn't receiving mail, or mail that was left out. Its number is red when something needs your attention.

The pages fill the window. In a narrow one, or with large text, the chosen message is under the list instead of beside it.

## Receive new mail

While the app runs, new mail is sorted and shown by itself. So is what you read, move or delete somewhere else. The app only sorts it: moving a message or marking it as read still needs a button.

| Service | How soon |
| --- | --- |
| Fastmail | Within seconds |
| Gmail | Within about 30 seconds. The app asks Gmail for news, because Google's own way of announcing mail needs more setup in Google Cloud |
| iCloud Mail | Within seconds for the inbox, and within 15 minutes for the other folders |

If Fastmail or iCloud won't announce new mail, the app asks them every minute instead. After a lost connection or sleep it tries again by itself, and Alerts says so if that goes on for a while.

- **The first check reads everything**, and later ones only what changed, also when you press Check mail again. The app reads everything again once a week, when you change how much mail to read, and when its rules are newer than what it saved.
- **The list doesn't move while you are using it.** New mail waits until the pointer rests and no dialog is open.
- **Closing the window leaves the app running**, with an icon in the menu bar or system tray. Click it to open the app, check mail again or quit. Opening the app again brings the window back too. Without a connected account, or with "Keep running when I close the window" off in Settings, closing the window quits the app.
- **Notifications** are for new unread mail in your inbox from your contacts, mail under Act soon, and what an [AI model](#let-an-ai-model-help) says needs you. They show the sender and the subject, also on a locked screen if your computer allows that, and never name a possible scam or spam. There are none while you are using the window or for mail that came while the app wasn't running.
- **An AI model on a remote service or your own server** reads new mail as it arrives, also while the window is closed. A model file on this computer waits until you open the window.

## Review your mail

Worth reading opens first. It and Review list recent unread mail that may be real, one line for each message, with the chosen one beside the list or under it. The Up and Down keys move through it.

Next to each message, here and on the other pages, is the folder it is in, such as Inbox, Spam or Bills > 2026. A Gmail message shows all its labels, or All Mail if it is archived without one.

- **At the top** is how many messages wait, how old the oldest is and what they may be about. The app works this out with fixed rules, also when an AI model helps. Press a button there to see only one group, or one account.
- **Take action…** says what a message is, if the app got it wrong or can't know. See [Flagging a message](#how-it-decides). It also has [Build rule…](#build-a-rule-from-a-message).
- **The groups** under Worth reading are Your contacts, Needs you, Others you know, Act soon, "Medical and USPS", Your rules, Found in Spam and Services you use, in that order. Review has Needs you, Not sure and Unverified. Mail from people comes before notices from companies. [How it decides](#how-it-decides) says what goes where.
- **Done** takes a message off the list. **Later** hides it until tomorrow. The next message takes its place, and Undo brings the last one back. It does the same after you flag one as a scam or spam.
- **Mark as read** and **File** are there if you [allow them](#file-and-mark-mail). Mark as read takes the place of Done. Mail found in Spam has **Move to Inbox** instead of File.
- **Cleared** lists what you took off the list, with a button to put each one back.

Done and Later are saved on this computer and change only this app's list. The message stays where it is in your mail service, and stays unread there until you open it. If the app later finds signs of a scam in a message you cleared, it still shows it under Scams.

Each account shows up to 200 messages in each group. When there are more, Alerts says so, and clearing some brings up the rest.

## Custom rules

Under Tools, Custom rules lists your own rules for where mail is listed. Medical mail and the USPS daily digest are always under Worth reading without one. The app comes with one rule, for the Porsche Club, which you can edit or remove like any other.

A rule has a name, a list to put its mail in, Worth reading or Ads, and at least one of these, one per line:

- **Words to look for**, in the sender's name or the subject. Capital letters and punctuation don't matter, but words have to match whole. A line with several words has to match as a whole.
- **Addresses or websites it comes from,** such as `name@example.com` or `example.com`. They count only if the mail service confirmed the address.
- **[Topics](#topics),** to tick in a list. So a rule can put Recipes under Worth reading, or Political under Ads.

- **Worth reading:** mail that matches is in the group Your rules, unless it already belongs in another group such as Your contacts. It is never suggested for deletion.
- **Ads:** mail that matches is under the heading Your rules, unless the app already lists it as spam. The rule doesn't make it a suggestion to delete. Mail from people you know, alerts, medical mail and anything you pinned, answered, filed or said is real stay where they are, and so does mail that also matches a rule for Worth reading. A topic alone also leaves out mail about a bill, an order or anything else that may matter.

[How it decides](#how-it-decides) says what a rule can't do. A change counts at once, in every account. For mail in Spam it may take until the next check.

**Have AI write a rule.** With [an AI model](#let-an-ai-model-help), describe the mail in your own words and press Write rules. The model writes at most three rules. It can use only addresses and websites of people who wrote to you, or ones you typed. For each rule the app itself finds the earlier mail that it would have matched and shows some of it. Nothing is saved until you press Save, and you can edit a rule first. If a rule can't do what you asked, the page says so.

## Suggested filters

Under Tools, Suggested filters lists filters that you could make in your mail service to delete or file mail, and says how to make each one. Mail Tidy never makes a filter itself.

Senders whose mail would go to the same place share one filter:

- **Mail you usually delete** is one filter, whatever the [topics](#topics) are.
- **Each folder** has one filter, for every sender whose mail belongs there.
- **No folder yet**, at the end, has senders without a topic or a folder, in one card for each company. They aren't in the number of filters.

Show senders lists who is in a filter. Press Keep on a sender to leave it out. It is then under Senders you keep, at the bottom, where Remove brings it back. A search that would be too long is split into more filters.

**Whole websites.** A filter that files mail can name a website, such as `example.com`, in place of each address there. It then also covers addresses that haven't written to you yet.

- The app does this by itself only if every sender it has seen at that website has the same topic, and none sent anything that looks important.
- Otherwise the filter names single addresses. Under Show senders, a button uses the whole website, and the page first says what else would be filed.
- A filter that deletes mail always names single addresses. So does one for a website that many senders share, such as `gmail.com` or `substack.com`.
- For iCloud, each address needs a rule of its own, so they are listed one by one in each card.

Where a folder is better than Trash, the page names one of yours if it can:

- the folder that has more than half of the mail you kept from that sender, and at least three messages. A folder for a year or a month counts as the one it is in
- otherwise, the folder you last [filed](#file-and-mark-mail) that sender's mail into
- otherwise, for senders with a topic, a folder with the topic's name. If you have none, the page says to make one

For senders without a topic or a folder, press Suggest folders with AI. The model picks from your folders or says that none fits, for at most 100 senders of each account each time. Its choices say "Suggested by AI". Folders show up after the next check of your mail.

## Build a rule from a message

Under Take action… on any message, and on each sender under Ads, Build rule… offers two things:

- **Change where Mail Tidy lists it** opens a new [custom rule](#custom-rules) with the sender filled in.
- **Make a filter in your mail service** shows a search to copy and the steps, for a filter that deletes or files the sender's mail. You make it there yourself.

The second isn't offered for possible scams, or if your mail service couldn't confirm the sender. Someone else may have used the address, and a filter would then catch the real sender's mail.

## File and mark mail

The app can move a message into one of your folders, to Trash or from Spam to your inbox, and mark one as read, in the mail service itself. This is off until you allow it for an account: in Settings, choose File and mark mail. Fastmail and Gmail need a second sign-in for it, because the first can only read.

- **Fastmail:** a second JMAP token that includes Email and isn't read-only. Fastmail lets such a token delete mail for good too. The app has no way to ask for that.
- **Gmail:** Google's sign-in opens once more. `gmail.modify` has to be added in your Google Cloud project first ([step 2](#connect-gmail-with-your-own-google-cloud-project)). Google's permission also covers writing and sending mail. The app has no way to do either.
- **iCloud Mail:** nothing more to sign in with. The password you gave already allows it, and the app starts to use it for this only once you click Allow.

**Choose your folders once.** Pick a folder such as Bills, then where in it mail goes: straight in, by year, or by year and month. The app suggests the way that folder is already laid out. Month folders can be named like `03`, `March`, `Mar`, `2026-03`, `03 March` or `03 - March`, in English.

**File** on a message lists those folders, with the full place it would go, such as Bills > 2026 > December. Another folder lists all the rest. Once you've filed mail from a sender, a second button files their next message in the same place with one click.

- The day the message arrived decides the year and month.
- If the folder for that year or month is missing, the app makes it. If the month is there under another of the names above, the app uses that one.
- The message leaves your inbox or archive and stays unread. In Gmail, its other labels stay.
- A message that is already in another folder, in Trash or in Spam isn't moved, and the app says why.
- Possible scams, mail under Ads and mail found in Spam have no File button.

**Trash** is on each message under Ads, but not on the cards for whole senders, where Trash is only a [mark](#colors-trash-and-keep). It takes the message out of every folder it is in. If a card stands for several messages from one sender, only the one shown is moved. Your mail service empties Trash by itself after a while.

**Move to Inbox** is on mail under Found in Spam. It only moves that message: later mail from the sender may still go to Spam.

**Mark as read** also takes the message off the app's list. It doesn't count as opening it, so it never makes the app trust a sender more.

The app says "Moved" or "Marked as read" only after the mail service confirms it. If something goes wrong, the message comes back to the list with the reason. Undo and Put back also reverse the change in the mail service, unless the message was moved since. Once you press Check mail again or reopen the app, a message you marked as read or moved to Trash is no longer listed anywhere in the app.

Stop changes deletes the second sign-in from this computer. To end it completely, also remove the token in Fastmail, or the app's access in your Google Account. For iCloud, the app goes back to only reading.

## Move secrets out of contacts

Contacts are copied to every device and many apps, so they are a bad place for passwords. The Contacts page finds those and helps you move them to 1Password.

1. **Check contacts** looks through the names, notes, phone numbers and custom fields of every connected account. It only does this when you press it. It lists contacts that hold a Social Security or card number, or anything labeled as a password, PIN, passport or account number. You see all of the contact's text, with dots for the secrets. **Show hidden text** shows them.
2. Under "To save in 1Password", check what the app found and what it calls each part. To add something else, such as a username, select it in the contact's text and press **Add selected text**. **Not a secret** takes a part off until the next check.
3. **Save to 1Password** asks which vault to use, makes one item with all parts, reads it back and compares. It is a Login if there is a username or password, and otherwise a Secure Note.
4. Take it out of the contact, in one of two ways. Neither changes your contacts yet:
   - Open 1Password and look at the item. Then tick **I opened 1Password and saw it there**, and press **Remove from contact**.
   - Press **Edit** and change the text yourself.
5. When you're done with all contacts, press **Apply…** at the bottom. It shows each change, before and after, and warns about anything you take out that isn't in 1Password. **Save** makes the changes. If one contact can't be changed, the others still are, and the app says why.

**To save to 1Password** you need its app and its [command-line tool](https://developer.1password.com/docs/cli/get-started/). On a Mac with Homebrew, that is `brew install 1password-cli`. Then turn on Integrate with 1Password CLI in 1Password, under Settings, Developer. Without it, the app still lists what it finds.

**To change contacts,** allow it once for each account, under Edit contacts in Settings:

- **Fastmail:** another JMAP token, with only Contacts and not read-only.
- **Gmail:** Google's sign-in opens once more. `contacts` has to be added in your Google Cloud project first ([step 2](#connect-gmail-with-your-own-google-cloud-project)).
- **iCloud Mail:** nothing more to sign in with. The app starts to use the password you gave for this only once you click Allow.

Each of these could also add and delete contacts. The app has no way to do either.

Good to know:

- **Change the passwords and PINs you find.** Copies may remain on phones that haven't synced and in backups.
- **It can't be undone in the app,** which keeps no copy. 1Password has what you saved there.
- **Changes you haven't saved** are gone when you close the window or check contacts again.
- **Some have to be changed by hand,** such as Fastmail's custom fields. The app says so.
- **It misses some,** mostly passwords without a label, and it only knows English labels.

## Topics

A topic is what a sender of mailing list mail mostly writes about: Recipes, Groceries, Restaurants, Shopping, Political, News, Charities, Travel, Money, Health and fitness, Home and garden, Pets, Entertainment, Learning and jobs, Technology or Social networks. Topics group Suggested filters and the lists under Ads, show as a label on messages, and can be used in [custom rules](#custom-rules).

Only automated mail from an address that your mail service confirmed gets a topic. People, possible scams and spam never do. A topic never makes mail look safer, and never makes it a suggestion to delete.

The first of these that has an answer decides:

1. **Your choice.** Press Choose a topic or Change topic on a sender under Ads or Suggested filters. You can also say that it has none, or add up to 20 topics of your own.
2. **The app's own lists**, of well-known websites and of words in the sender's name and subjects. If two topics fit equally well, it chooses none.
3. **An AI model**, if you press Sort senders with AI under Suggested filters. It looks at senders that still have no topic, at most 100 in each account each time, and can use your own topics too. What it chose is marked as the AI's.

In the Android app, a topic with three or more messages in the inbox has a section of its own. It uses only the app's own lists.

## Colors, Trash and Keep

| Color | On mail to read | Under Ads |
| --- | --- | --- |
| Green | Looks real: from someone you know, or real mail found in Spam | You marked it Keep |
| Yellow | Not sure and Unverified: look at it carefully. Also Act soon: an alert that can't wait | Not sure: you delete it sometimes, or there's just a lot of it. Also mail that looks like spam, and new list mail with a warning |
| Blue | A service you use | New list mail, and mail that your own rule lists there |
| Red | Possible scam, on a page of its own | Likely trash: you usually delete it, or you marked it Trash |

Under Ads, mark each sender Trash or Keep. To mark several at once, tick their boxes, the box of a whole topic, or Select all, and use the buttons in the bar at the top. Click a sender's marked button again to clear it. These marks are saved on this computer and decide which rules are suggested. They don't delete or move any mail.

## How it decides

- It compares each sender's mail in Trash with what was kept, starting from about where Trash begins. Opening an email counts for nothing.
- 60% or more deleted is "usually", 30% or more is "sometimes". Any other list with 20 or more older emails is asked about, not recommended.
- With fewer than 10 messages in Trash it says so instead of guessing.
- It can't tell who deleted something, so a Fastmail rule or another mail app that moves mail to Trash looks the same as her.
- Only mailing list mail can be suggested for deletion, and only once it is 14 days old.

The thresholds are at the top of `core/src/analyze.rs`.

**What counts as mailing list mail.** The app decides this itself and doesn't use Gmail's categories. Mail counts if the sender marked it as list mail, or if it has at least two of these signs:

- The address has sent three or more messages.
- The address is a role, such as `info@`, `noreply@` or `auto-reply@`.
- The same company also sends marked list mail.
- It comes from a mailing host, such as `email.shop.example`.
- The preview is padded with invisible characters.

Mail from personal providers such as gmail.com never counts unless it is marked. Neither does an unmarked message from an address that usually marks its mail, because that is more likely a receipt or an answer.

**People you know.** Your contacts are the people in your address book. Others you know are those you wrote to or marked as known.

**Services you use.** Notices from companies and other organizations, kept apart so that they don't crowd out mail from people. A message is here if it comes from one of these:

- Someone you know, if the address is a role such as `billing@`, `support@` or `noreply@`. That includes addresses in your contacts. A sender you only marked as known also counts if its mail looks like mailing list mail.
- A newsletter in your contacts that you usually delete, if it only ever sends mailing list mail and you never wrote to it, answered it or marked it as known. Addresses at personal providers such as gmail.com stay with your contacts.
- A sender you have a history with: three or more confirmed messages from that company that you opened and kept, the oldest at least 30 days old. The message itself must be confirmed and show no sign of a scam.

A person who writes from their own address at such a company isn't a service.

**Act soon.** Alerts from organizations about something that can't wait: an unexpected or new sign-in, a changed or reset password, a locked card or account, a declined payment, suspected fraud, a data breach, or a high or critical vulnerability. Scams copy these alerts, so one is here only if all of this is true:

- The mail service confirmed the address.
- You know the sender or have a history with it, or the address belongs to a government office or a company on the app's list.
- The message shows no sign of a scam. Urgent wording is allowed from a government office or a listed company.

Any other alert stays under "Not sure" or Scams. Even here, don't use the links in the message. Open the company's app or type its web address yourself.

**Needs you.** With [an AI model](#let-an-ai-model-help), messages that it thinks need something from you, whichever group they would be in otherwise. Mail from your contacts stays with your contacts, with those that need you first. Each message keeps its own color and advice, so a yellow one here is as uncertain as under "Not sure". A message that the AI is cautious about, or that links to a site URLScan calls malicious, isn't moved here.

**Medical and USPS, and Your rules.** Mail you always want to see. It is listed under Worth reading, even if the app would otherwise be unsure about it or leave it out as list mail, and it is never suggested for deletion. As with other mail, it is listed only while it is unread and recent. It is told apart like this:

- **The USPS daily digest:** only if the mail service confirmed that USPS sent it, because scammers often pose as USPS.
- **Medical:** words such as "prescription", "test results" or "clinic" in the subject or the sender. In mail that isn't list mail, words such as "appointment" and the first lines count too. Advertising for cures doesn't count.
- **Your rules:** what you wrote in a [custom rule](#custom-rules) for Worth reading. In confirmed mail that isn't list mail, the first lines count too.

Being here doesn't mean that a message is real. Notices from a website you put in a rule are listed as from a service, so only add ones you trust. Any other mail from a sender you don't know is still yellow and says "Not sure" or "Unverified", and a possible scam is still under Scams. A message that failed the mail service's check, or that has instructions for AI assistants, gets no special place. The words are in `core/src/always.rs`.

**Not sure.** Review lists this: unread mail from people the app doesn't recognize. Mail that may be personal comes first. Mailing list mail is there only if its subject mentions something like a bill, a card payment, an order, an account or a security problem. If the sender didn't mark it as list mail and the mail service confirmed the address, the first lines count too, but not for orders and deliveries, because most of those updates need nothing from you. If the mail service confirmed the sender's address, the message says so; that doesn't prove it's safe, because scammers can have real addresses too.

**Unverified.** Review also lists unread mail whose sender your mail service couldn't confirm, and says so on each message. It would otherwise be under "Not sure" or, if it is mailing list mail from the last 14 days, under Ads. Some real companies haven't set up what that check needs, so this alone never puts a message under Scams. But someone could also be using their address, so look carefully. Mail with several signs of a scam is still under Scams, and mail that looks like spam or matches your own rule is still under Ads. The Android app has no such group yet.

**Marking a sender as known.** Under "Not sure", "Unverified" and "Looks like spam", Known sender, under Take action…, treats a sender like one of your contacts: their mail is listed under Others you know, or under Services you use if a company sent it, and is never suggested for deletion. It covers that exact address, not the whole company. If nothing confirms that a message really came from a sender you marked, it stays under Review with a warning that someone could be using their address. Remove a mark at the bottom of Scams.

**Flagging a message.** Press Take action… on any message and choose what it is. The app sorts it again right away, and what you say counts for more than its own rules. Remove flag takes it back.

| You say | What happens to the message | Later mail from that address |
| --- | --- | --- |
| Real | It isn't doubted any more. From Scams it moves to "Not sure", or to the group for that sender if you know them. Offered only where the app has doubts | It isn't doubted for things real companies do too, such as urgent wording. The app still warns you if it asks for money or a password, or sends a program. If you said it about a message under "Looks like spam", the address is never listed there again, and its mail is still checked for scams |
| Scam | It goes to Scams | All of it goes to Scams. Other addresses at the same domain get a weaker sign. Mail from anyone that leads to the same site goes there too |
| Spam | It goes to "Looks like spam", under Ads | It goes there too, unless it may be a scam, or you pinned, answered or filed it |
| A note | It stays where it is and shows your note, such as "from my landlord" | An [AI model](#let-an-ai-model-help) that reads it is told your note. The app's own rules can't understand it |

A flag covers later mail only if the mail service confirmed the address, because otherwise someone could be using it. It never covers one of your contacts or someone you wrote to. Scam also leaves out well-known companies and senders you have a history with, because scammers send fake invoices through real companies. The app says each time whether it covers the sender.

**Sites from scams you flagged.** Scammers change their address more often than their site, so the app remembers where a scam you flag leads, by a link or a QR code. If some of its links ask you to sign in, pay or confirm something, only the sites of those and of QR codes count, because the rest often lead to the real company. These are never remembered: well-known companies, sites where anyone can have a page or a link, services that send newsletters for others, and sites of people you know or companies you have a history with. The app knows the common newsletter services, not all of them. If a site turns out to be innocent, remove it at the bottom of Scams.

What you say about a sender counts in every account and takes effect right away. It changes only this app's lists: nothing moves in your mail service, and neither the service nor the sender is told. Remove a sender, a site or a note at the bottom of Scams or Ads.

**Possible scams.** Fixed rules look for signs in unread mail, and each sign found is shown as a reason. One strong sign or two weaker ones list the message under Scams. A single weaker sign is added to the reasons of a message that was already listed.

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
| An attachment that can run a program | Hidden characters or instructions for AI assistants |
| A link that shows one site but opens another | A web address that can disguise where it goes |
| A link or QR code to the same site as a scam you flagged, unless a company you have a history with links there too | The same from someone you know, a company you have a history with or a sender you called real, or on the sender's own confirmed site |
| An address you flagged as a scam | Another address at the same domain as one you flagged as a scam, unless anyone can have an address there, or you know the sender or have a history with it |
| A web address on CERT Polska's list of scam sites, even from someone you know | A web address that is only on Phishing.Database's list, unless you know the sender |
| | A QR code from someone you don't know, unless the sender is confirmed and it opens their own site |
| | A request to sign in, pay or confirm something on a site that isn't the sender's, when the mail service couldn't confirm the address |

**Instructions for AI assistants** are flagged whoever sent them. Even a message from someone you know then goes under "Not sure" with the reason, because its sender is trying to manipulate what you're told. The app looks for common wordings, so it can miss some. An AI model, if you use one, looks for the rest. It turns the message yellow, and the app ignores everything else the model says about it.

Real mail shows some of these signs too, so a few count for less:

- **Newsletters** count clicks through other sites. A confirmed sender's link that shows its own site is no sign, and other mismatched links in confirmed list mail are a weaker one. So are those in confirmed mail from people you know, and links rewritten by a work mail system.
- **Services that write for others**, such as one that tells you about a comment on another website, name that website but open their own. That is a weaker sign once the service has sent you three or more confirmed messages, the oldest at least 30 days before, opened or not. It stays a strong one if the link asks you to do something, such as reset a password, review logins or pay.
- **Links to social sites and app stores**, as at the end of many messages, are no sign, and the app doesn't offer to check those sites. What counts is where the link really goes, not what it says or where it stands in the message.
- **Short links that belong to one company** aren't counted as shortened links, and may show that company's site. The app knows those of Google (such as `c.gle`), Microsoft (`aka.ms`), Amazon (`amzn.to`), Meta (`fb.me`) and Apple (`apple.co`). They don't make a message trusted, because scams have used them too. LinkedIn's `lnkd.in` and X's `t.co` can open any site, so they count as shortened links.
- **Companies you have a history with** aren't doubted for their name, urgent wording, reply address or short links. That takes three or more confirmed messages you opened and kept, the oldest at least 30 days old.

**Lists of scam sites.** Once a day, when it checks mail, the app downloads two public lists: [CERT Polska's](https://cert.pl/en/warning-list/), from Poland's national security team, and [Phishing.Database](https://github.com/Phishing-Database/Phishing.Database), which volunteers keep. It compares them with your mail on this computer, so nobody learns which sites your mail links to. Phishing.Database also names some innocent sites, so it counts for less. Neither list is used for sites where anyone can have a page, such as Google Sites, or for well-known companies. Alerts says if a list is missing or more than a week old.

**QR codes.** In recent unread mail from people you don't know, the app looks for QR codes in the pictures that came with the message, and checks the sites they open like any other link. It reads up to three pictures in a message, of up to 2 MB each. It doesn't look at pictures that are loaded from the web, because that would tell the sender you got the message. It also can't see codes in PDFs.

Government agencies are recognized by their `.gov` address. About 40 companies, mostly banks, shops, delivery services and online accounts, are recognized from a list in `core/src/companies.rs`; a company that isn't on it gets no such check.

Signs aren't proof, and a message without any isn't proven safe.

**Looks like spam.** Unread mailing list mail from the last 30 days, from a sender you have no history with, that shows at least two of these signs:

- Your mail service couldn't confirm the sender.
- It is marked as list mail but has no standard way to unsubscribe.
- The first mail from that sender came in the last month.
- Answers go to a different address.
- It offers a prize or something too good to be true.

Mail from government addresses, mail that mentions something like a bill or an appointment, and possible scams are never listed here, unless you flagged them as spam yourself.

**New list mail.** Unread mailing list mail from the last 14 days that isn't on any other page, such as newsletters and sales. It is under Ads so that you can see it, not as a suggestion to delete it. There is one card for each sender, grouped by [topic](#topics). A message with a warning has its own yellow card. If your mail service couldn't confirm the sender, it is under Unverified instead.

**Found in Spam.** A message is listed only if the mail service confirmed the sender's address, the app has read its text and found no sign of a scam, and you know the sender or have kept more of their mail than you deleted. Mailing list mail from a sender you don't know must also be about something that may matter, by the same rule as under "Not sure", so sales and newsletters stay in Spam. An important-sounding subject is never enough by itself, because scams have those too.

## Things that must stay true

- Mail is read with code that can't ask for a change and, except in iCloud, with a sign-in that is only used for reading. In `core/src/jmap.rs`, `Client` refuses any request not listed in `READ_METHODS`, apart from downloading a picture. In `core/src/gmail.rs`, it only sends GET requests, and its sign-in only asks for read-only permissions. In `core/src/imap.rs`, `Reader` can only ask what `Question` lists, and in `core/src/carddav.rs`, only what `Ask` lists.
- Mail changes only when the person presses a button, in an account where they allowed it. `Changer`, in `jmap.rs`, `gmail.rs` and `icloud/change.rs`, can only move one message, mark one as read or unread, or make one folder. Trash is a place it can move one to. It can't delete for good or send.
- A contact changes only when the person presses Save after looking at the changes, in an account where they allowed it. If the app said that something is in 1Password, it looks again first. `ContactChanger` in `core/src/contacts/mod.rs` can only change text in fields a contact already has. A secret found in a contact is never saved on this computer, logged or given to an AI model, and is shown only when the person asks.
- A sign-in goes only to the service it is for, over an encrypted connection. A key for an AI service goes only to the address it was saved for.
- The dashboard can save or remove a sign-in or key, but cannot read it back.
- No AI model reads mail until the person chooses one and, if mail would leave their network, agrees to where it goes. A model's answer never moves, deletes or marks mail, and never removes a warning.
- The dashboard can only open, check, mark or file something from the lists it was last given, and can only name an account that is connected. It never supplies an address, a date or a folder's name.
- Receiving mail in the background only reads. A notification never names a possible scam or spam.
- The app installs a new version of itself only if it is signed with the owner's key and is newer. The dashboard can ask for that, but never says what to install or from where.
- Mail text goes on the page with `textContent`, never as HTML.
- Protections in `core/src/analyze.rs` run before any suggestion is made.

It reads sender, subject, date, a short preview, the mail service's sender check and a few flags, plus your contacts' addresses and who you've written to. It saves these on this computer for each account, with what it found in the texts it read, so it can show them before the next check. For Gmail this also makes later checks faster. For iCloud, which has no previews, the app reads the first lines of each message itself, and doesn't keep more than the preview. It also saves what you mark as known, not a scam or not spam, your flags and notes, your custom rules, the sites that scams you flagged lead to, which messages you cleared, the folders you file into, with the one last used for each sender, and for iCloud which messages it moved. It saves your folders' names and which of them each message is in, to show where it is and to suggest folders. With AI reading on, it saves what the model wrote about each listed message, that message's headers, and the folders it chose for senders. Disconnecting an account deletes what was saved from it, and disconnecting the last one also deletes what you said about senders, your custom rules, the AI settings and every key. Your mail goes nowhere except between this computer and the mail service. What to know about that:

- **The text of recent unread messages is read**, and of mail in Spam that may be real, at most 300 in each full check. The app says when it did. It keeps the names of the sites they link to and a yes or no for each scam sign, and drops the text. It looks at the names of attachments. The only ones it downloads are pictures from people you don't know, to [look for QR codes](#how-it-decides), and it drops them right after.
- **Two lists of scam sites are downloaded** once a day from `hole.cert.pl` and `phish.co.za`. They learn that someone downloaded the list, and nothing about your mail.
- **A list of AI prices is downloaded** from `models.dev` when you press Find models, and when you use Fireworks or Claude and the saved prices are over a week old. The site learns that someone downloaded the list, and not which model you use.
- **GitHub is asked for a new version of the app** when it starts and once a day, unless you [turn that off](#updates). It learns that someone's copy asked or downloaded, and nothing about your mail.
- **A setup file holds what you chose to put in it**, encrypted, wherever you [save it](#use-the-same-setup-on-another-computer).
- **Who writes to you, how often, a few subjects and the names of your folders and topics go to an AI model** when you have it [write rules, suggest folders or sort senders by topic](#rules-folders-and-topics-from-ai). For a remote service, only after you agree to that too.
- **A site's address goes to URLScan** when you agree to check it, or when an AI model picks it from a doubtful message and you added a URLScan key.
- **A secret from a contact goes to 1Password** when you press Save to 1Password.
- **Messages under Worth reading and Review go to an AI model** if you [turn that on](#let-an-ai-model-help).
