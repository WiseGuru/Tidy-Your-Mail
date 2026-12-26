## FR-7: Settings panel

One place to manage accounts, API keys, light or dark mode, and the app's other choices.

**Built.** The settings are in the [README](../../mail-tidy/README.md#several-accounts-and-settings). **Left to do:** use each one in the app with a real account, and add, replace and remove a real URLScan key.

- **Keys and tokens are never shown.** The window can save or remove one but not read it back ([SECURITY.md](../SECURITY.md#what-is-protected)), so the panel only says "Saved" or "Not added".
- **No switch for a protection.** Read-only access, asking before each URLScan check and the scam rules are not settings.
- **A new limit applies at the next check**, because a scan can take hours and shouldn't start just because a menu changed.
- **Dark mode has its own colors**, in one block in `style.css`. Text has a contrast of at least 4.5 to 1 on its background, and the words beside red, yellow and green stay. Check both when adding a color.
- **The window stays hidden until its page has loaded** (`main.rs`), because an empty window is white and flashed before a dark page. `theme.js` runs before the stylesheet for the same reason.
- **It is a dialog in the main window.** A second window would need its own permissions.
- **The dialog's width doesn't follow the text size**, or the slider would move under the pointer while it is dragged.

**Closed on 2026-12-25**, checked in an isolated copy of the app on Linux, with the owner's two real accounts. Colors and text size applied at once and were kept after reopening. A real URLScan key was removed and added again, and a wrong one was refused without replacing it. The amount of mail to read was kept, and the Trash and Keep marks were cleared (with practice mail).
