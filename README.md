# Mail Tidy

Mail Tidy looks at your Fastmail, Gmail and iCloud Mail and suggests what to read, what could go and where to file things. It points out possible scams, and real mail that landed in Spam. It only reads your mail, unless you let it file messages and mark them as read, and it never sends mail or deletes any for good.

It is new and still being tested, so look twice before you act on a suggestion.

## Get it

Download it from the [latest release](https://github.com/WiseGuru/Tidy-Your-Mail/releases/latest):

| Your computer | File |
| --- | --- |
| Mac with Apple Silicon (M1 or newer) | the one that ends in `.dmg` |
| Debian, Ubuntu or Mint | `.deb` |
| Fedora or openSUSE | `.rpm` |
| Other Linux | `.AppImage` |

There is no version for Windows, Macs with Intel, or Linux on ARM.

**On a Mac,** the app isn't registered with Apple, so macOS blocks it the first time. Drag it to Applications and try to open it. Then go to System Settings > Privacy & Security, click Open Anyway and enter your password.

**For Gmail,** you need a Google Cloud project of your own, which is free but takes some steps: see [Connect Gmail](mail-tidy/README.md#connect-gmail-with-your-own-google-cloud-project). Fastmail and iCloud only need a token or an app password.

After that, the app [updates itself](mail-tidy/README.md#updates).

## More

- [How to use it, how it decides, and what leaves your computer](mail-tidy/README.md)
- [How it protects your mail](docs/SECURITY.md)

To report a security problem, use [Report a vulnerability](https://github.com/WiseGuru/Tidy-Your-Mail/security/advisories/new), which only the owner can see. Never put real mail in an issue.

## License

[GPL-3.0](LICENSE). The app includes [llama.cpp](https://github.com/ggml-org/llama.cpp), which is under the MIT license.
