// Fetches the pictures that `page_bench` shows a model: public screenshots that
// URLScan already has of real sign-in pages and of fake ones. No page is visited.
//
//     node bench/get-pages.mjs
//
// They go in bench/pages, which git ignores: they are other people's pages, and
// some of them are fakes.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

const at = (path) => new URL(path, import.meta.url);
const pages = readFileSync(at("cases/pages.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l));
const isPng = (bytes) => bytes.subarray(1, 4).toString() === "PNG";
mkdirSync(at("pages"), { recursive: true });
const missing = pages.filter((p) => /^[0-9a-f-]{36}$/.test(p.scan) && !existsSync(at(`pages/${p.scan}.png`)));
let gone = 0;
const fetchNext = async () => {
  for (let page = missing.pop(); page; page = missing.pop()) {
    const answer = await fetch(`https://urlscan.io/screenshots/${page.scan}.png`, { signal: AbortSignal.timeout(20_000) }).catch(() => null);
    const bytes = answer?.ok ? Buffer.from(await answer.arrayBuffer()) : null;
    if (bytes && isPng(bytes)) writeFileSync(at(`pages/${page.scan}.png`), bytes);
    else gone += 1;
  }
};
await Promise.all([1, 2, 3, 4].map(fetchNext));
console.log(`${pages.length - gone} of ${pages.length} pictures are there.${gone ? " URLScan no longer has the others." : ""}`);
