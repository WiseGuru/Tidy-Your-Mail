"use strict";

/* Joins the filters for single senders into one for each topic. Nothing here touches the
   page, so that scripts/filters.test.mjs can try it. */

/* Gmail is said to stop at about 1,500 characters, counted after some are written longer. */
const LONGEST_SEARCH = 1000;

/* Searches for all of these addresses and websites: more than one if they don't fit. */
function searchesFor(terms) {
  const parts = [];
  let part = [];
  const written = (some) => (some.length === 1 ? `from:${some[0]}` : `from:(${some.join(" OR ")})`);
  for (const term of terms) {
    if (part.length && written([...part, term]).length > LONGEST_SEARCH) {
      parts.push(part);
      part = [];
    }
    part.push(term);
  }
  if (part.length) parts.push(part);
  return parts.map(written);
}

/* The folder that most of these senders' mail already goes to, or null. */
function commonFolder(rules) {
  const counts = new Map();
  for (const { folder } of rules) if (folder) counts.set(folder.path, (counts.get(folder.path) || 0) + 1);
  const [most] = [...counts].sort((a, b) => b[1] - a[1]);
  return most ? most[0] : null;
}

/* What else a filter for the whole website would file, with the person's own choices counted. */
function alsoFiled(site, rules, all, choices) {
  const here = new Set(rules.map((r) => r.from_email));
  const others = new Map(site.others.filter((o) => !here.has(o.from_email)).map((o) => [o.from_email, o]));
  for (const address of site.addresses.filter((a) => !here.has(a))) {
    const rule = all.find((r) => r.from_email === address);
    const why = choices[address] === "keep" ? "You chose Keep" : rule?.action === "trash" ? "Another filter deletes its mail" : rule ? "You haven't chosen Trash or Keep" : null;
    if (why) others.set(address, { from_name: rule?.from_name || address, from_email: address, why });
  }
  return [...others.values()];
}

/* One filter for each topic, action and folder, most mail first, then the senders without
   a topic. `wanted` are the account's filters that the person's choices leave, `all` every
   one it has. `useSite` says whether they chose to use a whole website: true, false or
   undefined. `bySite`: the mail service can make a filter for one. */
function topicFilters({ wanted, all, choices, bySite, useSite }) {
  const groups = new Map();
  for (const action of ["trash", "folder"]) {
    const rules = wanted.filter((r) => r.theme && r.action === action);
    for (const topic of new Set(rules.map((r) => r.theme.name))) {
      const about = rules.filter((r) => r.theme.name === topic);
      const common = commonFolder(about);
      for (const rule of about) {
        const path = action === "folder" ? rule.folder?.path ?? common : null;
        const key = JSON.stringify([topic, action, path]);
        if (!groups.has(key)) groups.set(key, { key, topic, action, path, rules: [] });
        groups.get(key).rules.push(rule);
      }
    }
  }
  const joined = [...groups.values()].map(({ key, topic, action, path, rules }) => {
    const named = rules.find((r) => r.theme_folder)?.theme_folder;
    const folder = action === "trash" ? null
      : path ? { path, reason: rules.length > 1 ? "Mail from these senders already goes there." : rules[0].folder.reason }
      : named ? { path: named, reason: "You have a folder with this name." }
      : { path: topic, isNew: true, reason: "You don't have this folder yet, so make it first." };
    const sites = new Map();
    if (bySite && action === "folder") {
      for (const { site } of rules) {
        if (!site || sites.has(site.site)) continue;
        const others = alsoFiled(site, rules, all, choices);
        // Its own mail counts here too: a sender of orders shows that the website sends them.
        const isSafe = !others.length && !site.others.length;
        sites.set(site.site, { site: site.site, others, isSafe, used: useSite(key, site.site) ?? isSafe });
      }
    }
    const terms = new Set(rules.map((r) => (r.site && sites.get(r.site.site)?.used ? r.site.site : r.from_email)));
    return {
      key, topic, action, folder, rules, sites: [...sites.values()], terms: [...terms], searches: searchesFor(terms),
      byAi: rules.some((r) => r.theme.by_ai), recent: rules.reduce((n, r) => n + r.recent_count, 0),
    };
  }).sort((a, b) => b.recent - a.recent);
  return { joined, single: wanted.filter((r) => !r.theme) };
}
