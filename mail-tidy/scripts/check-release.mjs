// Release gate, run by .github/workflows/release.yml.
//
//     node scripts/check-release.mjs tag v0.4.0            before the build: is everything at this version?
//     node scripts/check-release.mjs manifest latest.json 0.4.0   after it: can every kind of installed app update?

import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");

/** Every place that states the desktop app's version. */
export function versions(read = (file) => readFileSync(path.join(ROOT, file), "utf8")) {
  const json = (file) => JSON.parse(read(file)).version;
  const toml = (file) => read(file).match(/^version = "([^"]+)"/m)?.[1];
  const locked = (file, name) => read(file).match(new RegExp(`name = "${name}"\\nversion = "([^"]+)"`))?.[1];
  return {
    "package.json": json("package.json"),
    "package-lock.json": json("package-lock.json"),
    "src-tauri/tauri.conf.json": json("src-tauri/tauri.conf.json"),
    "src-tauri/Cargo.toml": toml("src-tauri/Cargo.toml"),
    "src-tauri/Cargo.lock": locked("src-tauri/Cargo.lock", "mail-tidy"),
    "core/Cargo.toml": toml("core/Cargo.toml"),
    "core/Cargo.lock": locked("core/Cargo.lock", "mail-tidy-core"),
  };
}

export function tagProblems(tag, found, config) {
  const problems = [];
  if (!/^v\d+\.\d+\.\d+$/.test(tag)) problems.push(`"${tag}" isn't a version such as v0.4.0.`);
  for (const [file, version] of Object.entries(found)) if (`v${version}` !== tag) problems.push(`${file} says ${version}, not ${tag}.`);
  const updater = config.plugins?.updater ?? {};
  if (!updater.pubkey) problems.push("tauri.conf.json has no public key, so the app could never update.");
  if (updater.requireSignedVersion !== true) problems.push("requireSignedVersion is off, so an old version could pass as a new one.");
  if (!updater.endpoints?.length || updater.endpoints.some((e) => !e.startsWith("https://"))) problems.push("The updater has to use https.");
  return problems;
}

/** What each kind of installed app looks for. */
export const KINDS = ["darwin-aarch64-app", "linux-x86_64-appimage", "linux-x86_64-deb", "linux-x86_64-rpm"];

export function manifestProblems(manifest, version) {
  const problems = [];
  if (manifest.version?.replace(/^v/, "") !== version) problems.push(`It is for ${manifest.version}, not ${version}.`);
  for (const kind of KINDS) {
    const { url, signature } = manifest.platforms?.[kind] ?? {};
    if (!url?.startsWith("https://") || !signature) problems.push(`${kind} has no download or no signature.`);
  }
  return problems;
}

function main([what, ...rest]) {
  if (what === "tag") return tagProblems(rest[0] ?? "", versions(), JSON.parse(readFileSync(path.join(ROOT, "src-tauri/tauri.conf.json"), "utf8")));
  if (what === "manifest") return manifestProblems(JSON.parse(readFileSync(rest[0], "utf8")), rest[1]);
  return ["Use: tag <tag>, or manifest <file> <version>."];
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
  const problems = main(process.argv.slice(2));
  problems.forEach((problem) => console.error(problem));
  if (problems.length) process.exitCode = 1; else console.log("Ready.");
}
