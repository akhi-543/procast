// Finished commands must give their worker thread back: one leaked worker per interval run
// once grew the host to 1000 threads and 28 GB of committed memory.
// run: node --test exthost/host.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

/** Runs `source` as a no-view command; resolves with its messages once the worker thread is gone. */
async function runNoView(t, source) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "procast-host-"));
  const host = spawn(process.execPath, [fileURLToPath(new URL("./host.mjs", import.meta.url))], { stdio: ["pipe", "pipe", "inherit"] });
  t.after(async () => {
    const closed = new Promise((r) => host.on("exit", r));
    host.kill();
    await closed;
    fs.rmSync(dir, { recursive: true, force: true });
  });
  fs.writeFileSync(path.join(dir, "job.js"), source);
  const supportPath = path.join(dir, "data");
  const seen = [];
  const gone = new Promise((resolve) =>
    createInterface({ input: host.stdout }).on("line", (line) => {
      const m = JSON.parse(line);
      seen.push(m);
      // Only the host's own exit message carries `code`: the thread has really ended.
      if (m.t === "exit" && "code" in m) resolve(true);
    }),
  );
  host.stdin.write(JSON.stringify({ t: "run", run: 1, entry: path.join(dir, "job.js"), mode: "no-view", arguments: {}, preferences: {}, launchType: "background", environment: { supportPath } }) + "\n");
  let timer;
  const ended = await Promise.race([gone, new Promise((r) => (timer = setTimeout(r, 5000, false)))]);
  clearTimeout(timer);
  assert.ok(ended, "worker still alive 5 s after the command finished");
  return { seen, supportPath };
}

test("a finished no-view command ends its worker, after its last storage write and HUD", async (t) => {
  const { seen, supportPath } = await runNoView(
    t,
    `const { LocalStorage, showHUD } = require("@raycast/api");
     module.exports = async () => {
       setInterval(() => {}, 1000); // a leftover timer must not keep it alive
       LocalStorage.setItem("n", 7);
       showHUD("done");
     };`,
  );
  assert.equal(JSON.parse(fs.readFileSync(path.join(supportPath, ".procast-localstorage.json"), "utf8")).n, 7);
  assert.ok(seen.some((m) => m.t === "call" && m.method === "hud"));
});

test("a no-view command that fails reports it and ends its worker", async (t) => {
  for (const source of [`module.exports = async () => { throw new Error("boom"); };`, `throw new Error("boom");`]) {
    const { seen } = await runNoView(t, source);
    assert.match(seen.find((m) => m.t === "exit").error, /boom/);
  }
});

test("React is its production build, and neither the extension nor what it starts sees NODE_ENV", async (t) => {
  const { supportPath } = await runNoView(
    t,
    `const { LocalStorage } = require("@raycast/api");
     const { execFileSync } = require("node:child_process");
     module.exports = async () => {
       LocalStorage.setItem("react", "act" in require("react") ? "development" : "production");
       LocalStorage.setItem("jsx", "_store" in require("react/jsx-runtime").jsx("a", {}) ? "development" : "production");
       LocalStorage.setItem("env", String(process.env.NODE_ENV));
       LocalStorage.setItem("child", execFileSync(process.execPath, ["-p", "String(process.env.NODE_ENV)"], { encoding: "utf8" }).trim());
     };`,
  );
  const inherited = String(process.env.NODE_ENV);
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(supportPath, ".procast-localstorage.json"), "utf8")), { react: "production", jsx: "production", env: inherited, child: inherited });
});
