import assert from "node:assert/strict";
import test from "node:test";
import { FILES, thisTarget, verify, wanted } from "./get-engine.mjs";

test("keeps the server, each library once under the name it is loaded by, and the license", () => {
  assert.deepEqual(wanted([
    "llama-server", "llama-cli", "LICENSE", "libllama.so", "libllama.so.1", "libllama.so.1.2.0", "libggml-cpu-zen4.so", "libggml-rpc.so",
    "libllama-server-impl.so", "libllama-cli-impl.so", "ggml-rpc-server",
  ]), ["llama-server", "LICENSE", "libllama.so.1", "libggml-cpu-zen4.so", "libllama-server-impl.so"]);
  assert.deepEqual(wanted(["libllama.dylib", "libllama.1.dylib", "libllama.1.2.0.dylib", "libllama-server-impl.dylib"]), ["libllama.1.dylib", "libllama-server-impl.dylib"]);
  assert.deepEqual(wanted(["llama-server.exe", "llama.exe", "llama.dll", "llama-cli-impl.dll", "LICENSE-LLVM-OpenMP"]), ["llama-server.exe", "llama.dll", "LICENSE-LLVM-OpenMP"]);
});

test("keeps the rpc library on a Mac, where the server doesn't start without it", () => {
  assert.deepEqual(wanted([
    "llama-server", "ggml-rpc-server", "libggml-rpc.dylib", "libggml-rpc.1.dylib", "libggml-rpc.1.3.0.dylib",
  ]), ["llama-server", "libggml-rpc.1.dylib"]);
});

test("a download that isn't the known one is refused", () => {
  assert.throws(() => verify(Buffer.from("x"), FILES["aarch64-apple-darwin"][1]), /known hash/);
  verify(Buffer.from("x"), "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881");
});

test("names this computer the way Rust does", () => {
  assert.equal(thisTarget("linux", "x64"), "x86_64-unknown-linux-gnu");
  assert.equal(thisTarget("darwin", "arm64"), "aarch64-apple-darwin");
  assert.equal(FILES[thisTarget("darwin", "x64")], undefined);
});
