// Puts llama.cpp's server in src-tauri/engine, from where it ships in the app.
//
//     node scripts/get-engine.mjs            for this computer
//     node scripts/get-engine.mjs <target>   for another one, by its Rust name
//
// One fixed build, checked against the hashes below before anything is unpacked.
// To move to a newer one, take the build named in nightly-tag.txt of a stable
// llama.cpp release, and its hashes from GitHub.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const BUILD = "b13368";
export const FILES = {
  "x86_64-unknown-linux-gnu": ["ubuntu-vulkan-x64.tar.gz", "cf3808175fe69d93f2b5283a9585638603cb61a7b4e6bb7e03fc2f8994ebddd5"],
  "aarch64-unknown-linux-gnu": ["ubuntu-vulkan-arm64.tar.gz", "fc115b1915440b027e787cbeb323afca71c79f461ac3e264f0df744b0c4f31be"],
  "aarch64-apple-darwin": ["macos-arm64.tar.gz", "615d610946ca893197d29d6fe4fced29db4a65aafc06c6883617902cdf8b066c"],
  "x86_64-pc-windows-msvc": ["win-vulkan-x64.zip", "77549767d85ad0fa04d8c5823394baad7b24ee032e2f444b065c65d51e125a07"],
  "aarch64-pc-windows-msvc": ["win-vulkan-arm64.zip", "2ec662c8493b390b331fd7ac5162a7841f8c41555422f30767326817c0947400"],
};

const ENGINE = path.join(path.dirname(fileURLToPath(import.meta.url)), "../src-tauri/engine");
const ABOUT = "ABOUT.txt";
const STAMP = "build.txt";

export function thisTarget(platform = process.platform, arch = process.arch) {
  const cpu = { x64: "x86_64", arm64: "aarch64" }[arch] ?? arch;
  const system = { linux: "unknown-linux-gnu", darwin: "apple-darwin", win32: "pc-windows-msvc" }[platform] ?? platform;
  return `${cpu}-${system}`;
}

/** The server, what it loads and the licenses. The archive also has a dozen other tools. */
export function wanted(names) {
  // A library comes under up to three names, two of them links. It is loaded by the one with a single number.
  const loadedAs = /^(lib[^.]+)(?:\.so\.\d+|\.\d+\.dylib)$/;
  const numbered = new Set(names.map((n) => n.match(loadedAs)?.[1]).filter(Boolean));
  return names.filter((name) => {
    if (/^LICENSE/.test(name) || /^llama-server(\.exe)?$/.test(name)) return true;
    if (!/\.(so|dylib|dll)(\.|$)/.test(name)) return false;
    // For sharing work between computers, which the app never does. Only the Mac's server won't start without it.
    if (/rpc/.test(name) && !name.endsWith(".dylib")) return false;
    if (/-impl\./.test(name) && !/llama-server-impl\./.test(name)) return false;
    const library = name.match(/^(lib[^.]+)(?:\.\d+)*(?:\.so|\.dylib)/)?.[1];
    return !numbered.has(library) || loadedAs.test(name);
  });
}

export function verify(bytes, expected) {
  const actual = createHash("sha256").update(bytes).digest("hex");
  if (actual !== expected) throw new Error(`The download doesn't match its known hash.\nExpected ${expected}\nReceived ${actual}`);
}

async function main(target) {
  const stamp = path.join(ENGINE, STAMP);
  const now = `${BUILD} ${target}\n`;
  if (existsSync(stamp) && readFileSync(stamp, "utf8") === now) return console.log(`The engine is already ${now.trim()}.`);
  mkdirSync(ENGINE, { recursive: true });
  for (const old of readdirSync(ENGINE)) if (old !== ABOUT) rmSync(path.join(ENGINE, old));
  if (!FILES[target]) return console.log(`llama.cpp has no build for ${target}. The app will offer only a server or a remote service.`);

  const [ending, hash] = FILES[target];
  const archive = `llama-${BUILD}-bin-${ending}`;
  console.log(`Downloading ${archive}`);
  const response = await fetch(`https://github.com/ggml-org/llama.cpp/releases/download/${BUILD}/${archive}`);
  if (!response.ok) throw new Error(`GitHub answered ${response.status}.`);
  const bytes = Buffer.from(await response.arrayBuffer());
  verify(bytes, hash);

  const temp = mkdtempSync(path.join(tmpdir(), "mail-tidy-engine-"));
  try {
    writeFileSync(path.join(temp, archive), bytes);
    // The tar in Windows and macOS opens zip files too.
    execFileSync("tar", ["-xf", archive], { cwd: temp });
    const inner = path.join(temp, `llama-${BUILD}`);
    const from = existsSync(inner) ? inner : temp;
    const files = wanted(readdirSync(from));
    if (!files.some((f) => f.startsWith("llama-server"))) throw new Error("The download has no llama-server in it.");
    for (const file of files) copyFileSync(path.join(from, file), path.join(ENGINE, file));
    writeFileSync(stamp, now);
    console.log(`Added ${files.length} files to ${ENGINE}`);
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
  main(process.argv[2] ?? thisTarget()).catch((e) => { console.error(e.message); process.exitCode = 1; });
}
