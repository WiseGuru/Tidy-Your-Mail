"use strict";

/* What the Contacts page needs besides drawing it: where a selection is, and made-up
   contacts for the practice mailbox. Nothing here touches the page, so that
   scripts/contacts.test.mjs can try it. */

const PART_KINDS = {
  username: "Username", password: "Password", pin: "PIN", "social-security": "Social Security number", "payment-card": "Card number",
  passport: "Passport number", "account-number": "Account number", other: "Other text",
};

/* Where the picked text is in its field. `picked` has the pieces that the selection
   touches: where each starts in the field, how long it is, whether dots stand for it,
   and the part of what is shown that is selected. Of dots, all is taken. */
function pickedRange(picked) {
  const some = picked.filter((p) => p.to > p.from);
  if (!some.length) return null;
  const starts = some.map((p) => p.start + (p.dots ? 0 : p.from));
  const ends = some.map((p) => p.start + (p.dots ? p.length : p.to));
  return { start: Math.min(...starts), end: Math.max(...ends) };
}

/* Answers what the page asks of the app, for contacts that don't exist. The app's own
   rules are in core/src/contacts. This knows just enough to try the page. */
function practiceContacts() {
  const field = (place, label, text) => ({ place, label, text, editable: true });
  const contacts = [
    { id: 1, contact: "Home wifi", fields: [field("name", "First name", "Home wifi"), field("note", "", "Router in the hall\nuser: nora.w\npassword: Sunny-Day-24\nBought in 2021")], parts: [], items: [], draft: {} },
    { id: 2, contact: "Bank PIN", fields: [field("name", "First name", "Bank"), field("name", "Last name", "PIN"), field("phone", "mobile", "4821")], parts: [], items: [], draft: {} },
    { id: 3, contact: "Nora Whitfield", fields: [field("name", "First name", "Nora"), field("name", "Last name", "Whitfield"), field("note", "", "Likes green tea.\nSSN 123-45-6789"), field("phone", "home", "415-555-0132")],
      parts: [], items: [{ id: 90, title: "Social Security number from Nora Whitfield", vault: "Private" }], draft: {} },
  ];
  let next = 100;
  const add = (contact, at, value, kind, item = null) => contact.parts.push({ id: next++, field: at, start: contact.fields[at].text.indexOf(value), value, kind, found: true, item });
  add(contacts[0], 1, "nora.w", "username");
  add(contacts[0], 1, "Sunny-Day-24", "password");
  add(contacts[1], 2, "4821", "pin");
  add(contacts[2], 2, "123-45-6789", "social-security", 90);

  const isSecret = (part) => part.kind !== "username";
  const find = (id) => {
    const contact = contacts.find((c) => c.id === id);
    if (!contact) throw new Error("That isn't in the list any more.");
    return contact;
  };
  const pieces = (text, hidden, reveal) => {
    const all = [];
    let at = 0;
    const put = (end, isHidden) => {
      if (end > at) all.push({ text: isHidden && !reveal ? "" : text.slice(at, end), start: at, length: end - at, hidden: isHidden });
      at = Math.max(at, end);
    };
    for (const [start, end] of hidden.sort((a, b) => a[0] - b[0])) { put(start, false); put(end, true); }
    put(text.length, false);
    return all;
  };
  const before = (c, i, reveal) => pieces(c.fields[i].text, c.parts.filter((p) => p.field === i && isSecret(p)).map((p) => [p.start, p.start + p.value.length]), reveal);
  const after = (c, i, reveal) => pieces(c.draft[i], c.parts.filter((p) => isSecret(p) && c.draft[i].includes(p.value)).map((p) => [c.draft[i].indexOf(p.value), c.draft[i].indexOf(p.value) + p.value.length]), reveal);
  const isLeaving = (c, p) => p.field in c.draft && !c.draft[p.field].includes(p.value);
  const listed = (c, reveal) => ({
    id: c.id, account: "", contact: c.contact, changed: Object.keys(c.draft).length > 0,
    fields: c.fields.map((f, i) => ({ place: f.place, label: f.label, editable: f.editable, pieces: before(c, i, reveal) })),
    parts: c.parts.map((p) => ({ id: p.id, kind: p.kind, name: PART_KINDS[p.kind], text: isSecret(p) && !reveal ? "" : p.value, found: p.found, item: p.item })),
    items: c.items.map((i) => ({ ...i, removable: true, by_hand: false, removing: c.parts.some((p) => p.item === i.id) && c.parts.filter((p) => p.item === i.id).every((p) => isLeaving(c, p)) })),
  });
  const edit = (c, texts) => {
    const draft = { ...c.draft };
    for (const [i, text] of texts) if (text === c.fields[i].text) delete draft[i]; else draft[i] = text;
    if (!c.fields.some((f, i) => f.place === "name" && (draft[i] ?? f.text).trim())) throw new Error("A contact needs a name. Leave at least one part of it.");
    c.draft = draft;
  };
  const changed = () => contacts.filter((c) => Object.keys(c.draft).length);

  const commands = {
    contact_finds: () => contacts.map((c) => listed(c, false)),
    reveal_contact: ({ id }) => listed(find(id), true),
    contact_texts: ({ id }) => find(id).fields.map((f, i) => ({ field: i, place: f.place, label: f.label, text: find(id).draft[i] ?? f.text, editable: f.editable })),
    highlight_text: ({ id, field: at, start, end }) => {
      const c = find(id);
      const picked = c.fields[at].text.slice(start, end);
      const value = picked.trim();
      if (!value) throw new Error("Select some text first.");
      const from = start + picked.indexOf(value);
      const overlaps = (p) => p.field === at && p.start < from + value.length && from < p.start + p.value.length;
      if (c.parts.some((p) => overlaps(p) && p.item)) throw new Error("This is in 1Password already, so it can't be changed here.");
      c.parts = c.parts.filter((p) => !overlaps(p));
      const kind = /\s/.test(value) ? "other" : /\d/.test(value) || c.parts.some((p) => p.kind === "username") ? "password" : "username";
      c.parts.push({ id: next++, field: at, start: from, value, kind, found: false, item: null });
    },
    label_part: ({ id, part, kind }) => { find(id).parts.find((p) => p.id === part).kind = kind; },
    drop_part: ({ id, part }) => { find(id).parts = find(id).parts.filter((p) => p.id !== part); },
    hide_contact: ({ id }) => { contacts.splice(contacts.indexOf(find(id)), 1); },
    stage_removal: ({ id, item }) => {
      const c = find(id);
      for (const p of c.parts.filter((p) => p.item === item)) edit(c, [[p.field, (c.draft[p.field] ?? c.fields[p.field].text).replace(p.value, "")]]);
    },
    stage_edit: ({ id, texts }) => edit(find(id), texts),
    discard_edits: ({ id }) => { for (const c of contacts) if (id === null || c.id === id) c.draft = {}; },
    review_edits: ({ reveal }) => ({
      token: 0,
      contacts: changed().map((c) => ({
        id: c.id, account: "", contact: c.contact,
        fields: Object.keys(c.draft).map(Number).map((i) => ({ place: c.fields[i].place, label: c.fields[i].label, before: before(c, i, reveal), after: c.draft[i].trim() ? after(c, i, reveal) : [] })),
        leaving: c.parts.filter((p) => isLeaving(c, p)).map((p) => ({ name: PART_KINDS[p.kind], text: isSecret(p) && !reveal ? "" : p.value, in_1password: p.item !== null })),
      })),
    }),
    save_edits: () => changed().map((c) => {
      for (const [i, text] of Object.entries(c.draft)) c.fields[i].text = text;
      c.parts = c.parts.filter((p) => c.fields[p.field].text.includes(p.value)).map((p) => ({ ...p, start: c.fields[p.field].text.indexOf(p.value) }));
      c.contact = c.fields.filter((f) => f.place === "name").map((f) => f.text).join(" ").trim();
      c.items = c.items.filter((i) => c.parts.some((p) => p.item === i.id));
      c.draft = {};
      if (!c.parts.length) contacts.splice(contacts.indexOf(c), 1);
      return { id: c.id, contact: c.contact, error: null };
    }),
  };
  return async (command, args = {}) => {
    try { return commands[command](args); } catch (e) { throw e.message; }
  };
}
