# Android app: design and stages

The working plan for [FR-20](ROADMAP.md#fr-20-read-and-answer-mail-on-an-android-phone), which owns what was asked and decided. When the last stage ships, what is still true here moves to a page about the finished app, and this file goes.

- [How it is built](#how-it-is-built)
- [Services](#services)
- [The inbox](#the-inbox)
- [The open message](#the-open-message)
- [AI reading](#ai-reading)
- [New mail](#new-mail)
- [Stages](#stages)
- [What the trials showed](#what-the-trials-showed)
- [What other mail servers do](#what-other-mail-servers-do)
- [Toolchain](#toolchain)
- [How each stage is checked](#how-each-stage-is-checked)
- [Needed from the owner](#needed-from-the-owner)

## How it is built

One set of rules, in Rust, used by both apps. The phone's interface is native: Kotlin and Compose.

| Part | What it does |
| --- | --- |
| `mail-tidy/core/` | The rules, shared with the desktop, and `inbox.rs`, which gives every message a group. The cargo feature `phone` adds what only the phone asks of a mail service. Gains `send.rs` |
| `mail-tidy/mobile/` | Rust: sync, the mail database (SQLite) and the bindings for Kotlin (UniFFI). It also runs on Linux, so most tests need no phone |
| `mail-tidy/android/` | The app: screens, and sign-ins in Android's Keystore. Gains notifications and the service that waits for mail |

The database is in Rust because the rules need the whole mailbox at once, for a sender's history and for what the person usually deletes. Kotlin gets only the messages it shows.

Gradle builds the Rust library and writes the Kotlin that calls it (`android/app/build.gradle.kts`). `Engine` in `mobile/src/engine.rs` is all that Kotlin sees of it.

## Services

| Service | Reading and changing | Sending | New mail | Sign-in |
| --- | --- | --- | --- | --- |
| Fastmail | JMAP | JMAP | JMAP event stream | API token, and later "Sign in with Fastmail". Fastmail's Basic plan [has no API tokens](https://www.fastmail.com/help/articles/5254602856719) |
| Gmail | IMAP | SMTP | IMAP IDLE | [App password](https://support.google.com/accounts/answer/185833): needs 2-Step Verification, and isn't offered for work accounts or with Advanced Protection |
| iCloud, Yahoo and others | IMAP | SMTP | IMAP IDLE | App password |

- **Gmail through its API** is [FR-21](ROADMAP.md#fr-21-connect-gmail-through-its-api-on-the-phone).
- **Outlook.com is left out**, because it needs Microsoft's own sign-in.
- **Contacts** come from the phone's address book, if the person allows it, and from Fastmail.
- **A message's id** is Gmail's own in hex, as on the desktop, so marks fit both apps. Elsewhere it is made from the folder, its `UIDVALIDITY` and the number. A move changes that id, so marks have to follow it.

## The inbox

- **Every message in the inbox has a group.** The desktop's lists hold only recent unread mail, and ordinary newsletters are in none of them. In a mail client that would hide mail.
- **The order** is Your contacts, Needs you, Others you know, Act soon, Found in Spam, Not sure, Services you use, and last a new group, Newsletters and the rest. Each [topic](../mail-tidy/README.md#topics) with three or more messages there has a section of its own just before it.
- **Possible scams and Looks like spam** have screens of their own, with a count at the top of the inbox.
- **Read mail stays in its group**, under the unread. A button switches to one list by date.
- **How:** `Sorter` in `analyze.rs` decides about one message, for both apps.

## The open message

From the top: the sender and whether the address was confirmed, warnings with their reasons, the AI's summary and caution, the message, its attachments. The buttons are Archive, File, Trash and, once sending is built, Reply. Under More: Mark as known, Not a scam, Not spam, Later, Check a site and Show headers.

- **HTML is cleaned in Rust** and shown in a WebView without JavaScript, network or any connection to the app's code.
- **Pictures from the web** load only after Show pictures. A possible scam doesn't have that button.
- **A link shows its real site first.** In a possible scam, links don't open.

## AI reading

It works as [on the desktop](../mail-tidy/README.md#let-an-ai-model-help), with the same consent and the same [limits](SECURITY.md#text-aimed-at-ai-assistants). The inbox offers it once. The choices are Fireworks, Claude or another service that works like OpenAI's. A server at home isn't one of them, because Android asks for one more permission to reach it.

It also reads mail that isn't new, when the person opens it.

## New mail

- **One connection for each account stays open**, in a foreground service of type `specialUse`. The type `dataSync` is [stopped after 6 hours a day](https://developer.android.com/develop/background-work/services/fgs/timeout), and [can't start when the phone does](https://developer.android.com/about/versions/15/behavior-changes-15).
- **Android shows a permanent notification** for it, and setup asks to leave the app out of battery optimization, because the phone's sleep mode [cuts the network](https://developer.android.com/training/monitoring-device-state/doze-standby) otherwise.
- **A check about every 15 minutes** runs as well, in case the connection was lost. An account can be set to that alone.
- **The rules run before a notification appears.** Your contacts, Act soon and Needs you make a sound, the other groups don't, and possible scams never notify.

## Stages

Each is a session of its own and ends with something to try.

1. **IMAP, groups and sync, without a phone.** Built, except that `read_auth` doesn't know the name that Yahoo uses for its sender check. Until then nothing from Yahoo counts as confirmed, as at an unknown service, and Alerts says so.
2. **First usable version.** Built: accounts, inbox, open message, folders, search, the changes with Undo, marks, Later, Alerts and all scam checks. [What was tried](TESTING.md#state-on-android) was in the emulator, so it stays open until it works with real accounts on a phone.
3. **New mail at once, and notifications.**
4. **AI reading and the rest of the desktop's features.** AI reading is built, with the list of models, prices and costs. Left are checking links with URLScan, flagging a message, folders to file into, topics from AI and of the person's own, "Could go" and "Suggested filters", with searches for rules in Fastmail and Gmail only.
5. **Writing and sending.** New, Reply, Reply all, Forward, drafts, attachments, signature, and 10 seconds to undo. Answering a possible scam, or an address that isn't the sender's, asks first. If the connection drops while sending, the app says that the message may have been sent, and never sends it again by itself. `mail-builder` (MIT or Apache-2.0) could write the messages, but wasn't tried.
6. **Public release.** "Sign in with Fastmail", which [needs no registration for native apps](https://www.fastmail.com/dev/). Opening a setup file from the desktop. A signed download on GitHub, a setup guide and a security review.

## What the trials showed

Both trials ran on 2026-12-25 with throwaway code.

**The core runs on Android.** It builds for `arm64-v8a` and `x86_64` without a change to its code. In an emulator with Android 17 and 16 KB pages, the rules sorted the practice mailbox, the core downloaded the list of prices over HTTPS, and SQLite's full-text search found a word with an umlaut. A panic in Rust reached Kotlin as an exception, and the app went on.

- **HTTPS and IMAP on Android use `rustls` with Mozilla's certificate authorities**, built into the app (`core/Cargo.toml`). The desktop still uses the system's. Someone whose own mail server has a private certificate can't connect that way, which [happened to a Hyperbox user](https://github.com/daedlock/hyperbox/issues/682) with a company's server for sending. `rustls-platform-verifier` asks Android instead, but wasn't tried.

**`async-imap` 0.12 does what the app needs**, tried against Dovecot 2.4.5: folder roles, headers, one text part cut to a length without its attachments, word of new mail through IDLE, moving, and what changed or left since the last time. Reading left every message unread. What to know when using it:

- **`uid_mv` drops the message's new number.** Send the command with `run_command` and read `COPYUID` from the answers.
- **`EXAMINE` gives no `HIGHESTMODSEQ`** on Dovecot until `ENABLE CONDSTORE` was sent.
- **Folder names have to be written in modified UTF-7** by the app. Dovecot refuses them otherwise. A line break in a name is refused by the library.
- **Backslashes and quotes in Gmail's label names arrive still escaped**, so `\Inbox` comes as `\\Inbox`. If a label's name is sent as an IMAP literal, all labels of that message are missing. Gmail's fields were tried only with a stand-in server, in the form [Google documents](https://developers.google.com/workspace/gmail/imap/imap-extensions).
- **A copy's place is in the last line of the answer** (`COPYUID`), which the library reads. `Changer` in `imap/change.rs` moves one message with it on any server that has `UIDPLUS`, and `moved.rs` keeps marks on a message whose id changed.
- **`fetch` and `uid_search` take a refusal for an empty answer**, so mail would be missing without a word. `Reader::ask` reads the answers itself and checks the last line.
- **Its parser has no limit for nesting.** 10,000 nested parts, which a sender can write, end the app with a full stack. `Guarded` in `imap.rs` refuses them first.
- **Its errors quote what couldn't be read**, which can be mail. Never show or log them.
- **A stand-in server for tests must read whole lines**, because a command can arrive in pieces.

## What other mail servers do

From bug reports of [Hyperbox](https://github.com/daedlock/hyperbox), another mail client in Rust. None of this was tried here.

**Seen on real servers:**

- **GoDaddy refuses a search with more than 32 parts**, and each `OR` counts as one. A search for 16 Message-IDs works, and one for 17 doesn't ([#685](https://github.com/daedlock/hyperbox/issues/685), [#686](https://github.com/daedlock/hyperbox/pull/686)).
- **Yandex answers every search by Message-ID with `NO [UNAVAILABLE]`**, which sounds temporary but isn't, so trying again never ends ([#664](https://github.com/daedlock/hyperbox/issues/664)).
- **Alibaba refuses some searches** as invalid ([#602](https://github.com/daedlock/hyperbox/issues/602)).

So sync must not depend on a search by Message-ID, and trying again needs a limit.

**Seen only on Hyperbox's test server:**

- **A line that can't be read** isn't a deleted message. Hyperbox dropped messages that were still there ([#629](https://github.com/daedlock/hyperbox/issues/629)).
- **A plain `NO` to opening a folder** doesn't mean that the folder is gone. Hyperbox lost the change it was about to make ([#596](https://github.com/daedlock/hyperbox/issues/596)).

## Toolchain

Versions used in the trials: NDK 29.0.14206865, SDK platform 37.0, `cargo-ndk` 4.1.2, UniFFI 0.33, JNA 5.18.1, JDK 21, and Gradle and its plugins as in `ReWrite-Android-Text-Editor`. The lowest Android version is 8 (API 26). `cargo-ndk` with this NDK aligns the library for 16 KB pages without further settings.

```bash
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
export ANDROID_NDK_HOME=~/Android/Sdk/ndk/29.0.14206865
cargo ndk -t arm64-v8a -t x86_64 -P 26 build --lib    # from mail-tidy/core
```

The test server is `docker.io/dovecot/dovecot`, with `USER_PASSWORD` set to `{PLAIN}` and a password. Any user name works. It listens for IMAP over TLS on port 31993, with a self-signed certificate. Bind it to `127.0.0.1`.

The emulator needs the system image `android-37.0/google_apis_ps16k/x86_64`. Start it with `-gpu swiftshader_indirect`, so that it takes no memory from the graphics card.

## How each stage is checked

- **The desktop stays as it is.** Before `reading_lists` changes, save what it returns for a large grid of invented messages, and compare afterwards. All tests and clippy pass.
- **No message is lost.** A test shows that every message in the inbox is in exactly one group.
- **Changes are exact.** Tests compare each command that changes or sends mail in full. A run against Dovecot covers moving, reconnecting and a folder that was made anew.
- **Reading changes nothing.** After a full sync, the server's unread counts are the same.
- **Hostile mail does nothing.** With scripts, trackers, forms, hidden text and huge messages, a local server that logs requests sees none when a message is opened.
- **In the emulator:** the real flow, with invented mail.
- **On the owner's phone:** a night of waiting for mail, battery use, a restart, changing from Wi-Fi to mobile data, and 10,000 messages. The checks by hand go into [TESTING.md](TESTING.md#by-hand) as each stage ends.

## Needed from the owner

| Before | What |
| --- | --- |
| Stage 1 closes | The headers of one real Yahoo message, if there is such an account |
| Stage 2 closes | The [checks by hand](TESTING.md#by-hand) on a phone, with real accounts |
| Stage 6 | A Google Android developer account for [full distribution](https://support.google.com/android-developer-console/answer/16640817), which costs $25 once and checks an identity. Google [requires it for apps from outside the Play Store](https://android-developers.googleblog.com/2026/03/android-developer-verification-rolling-out-to-all-developers.html) worldwide from 2027 |
| Stage 6 | A license for the repo, which has none |
