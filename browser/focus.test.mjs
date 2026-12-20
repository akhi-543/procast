import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

// background.js with just enough of `chrome` to load; Focus is set through its `handle`.
async function focusing(mode, sites, tabs = [], updates = []) {
  const hook = { addListener() {} };
  const chrome = {
    runtime: { onMessage: hook, onStartup: hook, onInstalled: hook, getURL: (p) => p, connectNative() { throw new Error("no host"); } },
    tabs: { onUpdated: hook, query: async () => tabs, update: (id, props) => updates.push([id, props]) },
    alarms: { create() {}, onAlarm: hook },
    windows: { getLastFocused: async () => ({}) },
  };
  const sandbox = { chrome, URL, URLSearchParams, navigator: { userAgent: "Chrome/1" }, importScripts() {}, ytm: { setup() {} } };
  vm.runInNewContext(readFileSync(new URL("background.js", import.meta.url), "utf8"), sandbox);
  await sandbox.handle({ t: "focusSites", mode, sites, snooze: 3 });
  return sandbox.blockedHost;
}

test("allow mode: a page rule lets through that page, not the rest of its site", async () => {
  const blockedHost = await focusing("allow", ["youtube.com/watch?v=dQw4w9WgXcQ", "reddit.com/r/rust"]);
  assert.equal(blockedHost("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=5"), null);
  assert.equal(blockedHost("https://youtu.be/dQw4w9WgXcQ"), null);
  assert.equal(blockedHost("https://m.youtube.com/watch?v=other"), "m.youtube.com");
  assert.equal(blockedHost("https://www.youtube.com/"), "youtube.com");
  assert.equal(blockedHost("https://old.reddit.com/r/Rust/comments/1"), null);
  assert.equal(blockedHost("https://reddit.com/r/rustlang"), "reddit.com");
});

test("block mode: a site rule still covers its subdomains only", async () => {
  const blockedHost = await focusing("block", ["music.youtube.com"]);
  assert.equal(blockedHost("https://music.youtube.com/watch?v=x"), "music.youtube.com");
  assert.equal(blockedHost("https://www.youtube.com/watch?v=x"), null);
});

test("block mode: the blocked page names the rule that matched, snooze stays keyed by the host", async () => {
  const updates = [];
  const blockedHost = await focusing("block", ["youtube.com/shorts"], [{ id: 7, url: "https://www.youtube.com/shorts/abc" }], updates);
  assert.equal(blockedHost("https://www.youtube.com/shorts/abc"), "youtube.com");
  assert.equal(updates.length, 1);
  const q = new URL(updates[0][1].url, "http://x/").searchParams;
  assert.deepEqual([updates[0][0], q.get("site"), q.get("host")], [7, "youtube.com/shorts", "youtube.com"]);
});
