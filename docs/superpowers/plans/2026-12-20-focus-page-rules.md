# Focus Page Rules Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A pasted link in the Focus form can be a rule for that page only ("Allow this page" / "Block this page"), next to the whole-site rule.

**Architecture:** A site rule is text: `host` or `host/path` (YouTube video: `youtube.com/watch?v=<id>`). `focus::norm_page` makes that text from a typed link and from a visited URL; `focus::covers` matches. `background.js` mirrors the two functions for tab navigations. The Block/Allow menu offers both rows for a link with a path.

**Tech Stack:** Rust (gpui app), plain JS MV3 service worker, `node:test`.

**Spec:** `docs/superpowers/specs/2026-12-20-focus-page-rules-design.md`

## Global Constraints

- Build clean before any commit: `cargo clippy --all-targets` no warnings, `cargo test` green, `node --test "browser/*.test.mjs"` green.
- Shared target dir: `find src -name '*.rs' -exec touch {} +` then `CARGO_TARGET_DIR=D:/Pro/akscast/target cargo ...`, one cargo run at a time.
- Categories, Screen Time (`wellbeing.rs`) and `norm_site` callers stay domain-only.
- Commit only once the user okays committing.

## Review Focus

- Old `focus.json` sessions (bare domains) keep blocking exactly as before.
- Whole-site rule on a YouTube subdomain (`music.youtube.com`, block mode) still blocks its videos.
- Case: a YouTube id keeps its case (`dQw4w9WgXcQ`); paths match case-insensitively.
- `reddit.com/r/rust` must not cover `reddit.com/r/rustlang`, nor `notreddit.com/r/rust`.
- A link typed without scheme (`youtube.com/watch?v=abc`) gives the same rule as with one.

---

### Task 1: Page rules in `focus.rs`

**Files:**
- Modify: `src/focus.rs` (`Session::new`, `blocked_site`, `blocked_url`, `typed_pick`, `pick_look`, new `norm_page`, `covers`; tests module at the end)

**Interfaces:**
- Produces: `pub fn norm_page(s: &str) -> String`; `fn covers(rule: &str, url: &str) -> bool`; `Session::blocked_site(&self, site: &str) -> bool` now takes a host or a full URL; `typed_pick` returns `site:host/path` for a link with a path; `pick_look` gives `g::LINK` for such a token.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_link_to_one_page_is_a_page_rule() {
    assert_eq!(norm_page("https://www.YouTube.com/watch?v=dQw4w9WgXcQ&t=30&list=PL1#x"), "youtube.com/watch?v=dQw4w9WgXcQ");
    assert_eq!(norm_page("https://youtu.be/dQw4w9WgXcQ?si=abc"), "youtube.com/watch?v=dQw4w9WgXcQ");
    assert_eq!(norm_page("m.youtube.com/watch?v=dQw4w9WgXcQ"), "youtube.com/watch?v=dQw4w9WgXcQ");
    assert_eq!(norm_page("https://GitHub.com/Rust-Lang/rust/?tab=x"), "github.com/rust-lang/rust");
    assert_eq!(norm_page("https://www.reddit.com/"), "reddit.com");
    assert_eq!(norm_page("reddit.com"), "reddit.com");
    assert_eq!(norm_page(&norm_page("https://youtu.be/dQw4w9WgXcQ")), "youtube.com/watch?v=dQw4w9WgXcQ", "idempotent");
}

#[test]
fn a_page_rule_covers_its_page_and_the_ones_under_it() {
    let v = "youtube.com/watch?v=dQw4w9WgXcQ";
    assert!(covers(v, "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=5"));
    assert!(covers(v, "https://music.youtube.com/watch?v=dQw4w9WgXcQ"));
    assert!(!covers(v, "https://www.youtube.com/watch?v=other"));
    assert!(!covers(v, "https://www.youtube.com/"));
    assert!(covers("reddit.com/r/rust", "https://old.reddit.com/r/Rust/comments/1"));
    assert!(!covers("reddit.com/r/rust", "https://reddit.com/r/rustlang"));
    assert!(!covers("reddit.com/r/rust", "https://notreddit.com/r/rust"));
    assert!(covers("music.youtube.com", "https://music.youtube.com/watch?v=x"), "a whole-site rule matches the real host");
    assert!(!covers("music.youtube.com", "https://www.youtube.com/watch?v=x"));
}

#[test]
fn allow_mode_with_one_video_lets_only_it_through() {
    let s = Session::new("Watch", Mode::Allow, &[], &["https://youtu.be/dQw4w9WgXcQ".into()], 25, false, SystemTime::now());
    assert_eq!(s.sites, ["youtube.com/watch?v=dQw4w9WgXcQ"]);
    assert!(!s.blocked_site("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1"));
    assert!(s.blocked_site("https://www.youtube.com/watch?v=other") && s.blocked_site("youtube.com"));
    let mut f = Focus::default();
    f.session = Some(s);
    assert_eq!(f.blocked_url("https://www.youtube.com/shorts/x").as_deref(), Some("youtube.com"));
}

#[test]
fn a_typed_link_keeps_its_page() {
    assert_eq!(typed_pick("https://www.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(), Some("site:youtube.com/watch?v=dQw4w9WgXcQ"));
    assert_eq!(typed_pick("Reddit.com").as_deref(), Some("site:reddit.com"));
    assert_eq!(pick_look("site:github.com/rust-lang/rust"), (g::LINK, "github.com/rust-lang/rust".into()));
    assert_eq!(pick_look("site:x.com").0, g::GLOBE);
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test focus::tests` — Expected: FAIL, `norm_page` / `covers` not found.

- [ ] **Step 3: Implement**

`norm_page`: host from `norm_site`; take the raw text after `://` and after the host, cut `#`, split `?`; trim trailing `/`. Then, in order: `youtu.be` with a path → `youtube.com/watch?v=<path without />` (case kept); host `youtube.com` or `*.youtube.com` with path `/watch` (any case) and a non-empty `v=` → `youtube.com/watch?v=<v>`; empty path → host; else `host + path.to_lowercase()`.

`covers`: split `rule` at its first `/` into `(rh, rp)`; the page is `norm_site(url)` when `rp` is empty, else `norm_page(url)`, split the same way into `(ph, pp)`; true when `ph == rh` or ends with `.rh`, and `rp` is empty, `pp == rp`, or `pp` starts with `rp + "/"`.

`Session::new`: sites through `norm_page` instead of `norm_site`. `blocked_site`: `sites.iter().any(|s| covers(s, site))` replaces the host compare; doc says host or URL. `blocked_url`: still returns the host, but checks `blocked_site(url)`. `typed_pick`: `norm_page` instead of `norm_site`; the host part (before the first `/`) must contain a `.`. `pick_look`: a `site:` id containing `/` gets `g::LINK`.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test focus::` — Expected: PASS, including the existing `blocked_site` tests.

- [ ] **Step 5: Commit** (once okayed) `feat(focus): rules for one page, not only a whole site`

### Task 2: Menu offers "this page" and "all of the site"

**Files:**
- Modify: `src/main.rs` (`site_lead`, its test `the_block_menu_lists_what_is_not_picked_and_a_typed_website`)

**Interfaces:**
- Consumes: `focus::typed_pick`, `focus::pick_look` (Task 1).

- [ ] **Step 1: Add to the existing test**

```rust
site_lead(&mut entries, "Allow", "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3");
assert_eq!(
    entries.iter().take(2).map(|e| (e.label.as_str(), e.id.as_str(), e.always)).collect::<Vec<_>>(),
    [("Allow this page", "site:youtube.com/watch?v=dQw4w9WgXcQ", true), ("Allow all of youtube.com", "site:youtube.com", true)]
);
assert_eq!((entries[0].sub.as_str(), entries[0].icon), ("youtube.com/watch?v=dQw4w9WgXcQ", Some(g::LINK)));
site_lead(&mut entries, "Block", "x.com");
assert_eq!((entries[0].label.as_str(), entries[1].always), ("Block x.com", false), "both page rows go when the text changes");
```

- [ ] **Step 2: Run to verify it fails** — `cargo test block_menu` FAIL (label is "Allow youtube.com/watch?v=…").

- [ ] **Step 3: Implement** in `site_lead`: when the pick's value contains `/`, insert "`{verb} this page`" (`sub` = the page text) and then "`{verb} all of {host}`" with id `site:{host}` and `g::GLOBE`, both `always`. Otherwise unchanged.

- [ ] **Step 4: Run** `cargo test block_menu` PASS.

- [ ] **Step 5: Commit** (once okayed) `feat(focus): the menu offers this page or the whole site`

### Task 3: The companion matches pages

**Files:**
- Modify: `browser/background.js` (header comment for `focusSites`, `blockedHost`, new `pageKey`, `covers`)
- Create: `browser/focus.test.mjs`

**Interfaces:**
- Mirrors Task 1: `pageKey(url) -> string | null` = `norm_page` for an http(s) URL (null otherwise); `covers(rule, url) -> bool` = Rust `covers`.

- [ ] **Step 1: Write the failing test** — load `background.js` in `vm` as `active.test.mjs` does (add `tabs.query: async () => []`), send `{t: "focusSites", mode: "allow", sites: ["youtube.com/watch?v=dQw4w9WgXcQ", "reddit.com/r/rust"], snooze: 3}` through `handle`, then assert with the sandbox's `blockedHost`:

```js
assert.equal(blockedHost("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=5"), null);
assert.equal(blockedHost("https://youtu.be/dQw4w9WgXcQ"), null);
assert.equal(blockedHost("https://m.youtube.com/watch?v=other"), "m.youtube.com");
assert.equal(blockedHost("https://www.youtube.com/"), "youtube.com");
assert.equal(blockedHost("https://old.reddit.com/r/Rust/comments/1"), null);
assert.equal(blockedHost("https://reddit.com/r/rustlang"), "reddit.com");
```
And in block mode with `["music.youtube.com"]`: `blockedHost("https://music.youtube.com/watch?v=x") === "music.youtube.com"`, `blockedHost("https://www.youtube.com/watch?v=x") === null`.

- [ ] **Step 2: Run** `node --test "browser/*.test.mjs"` — Expected: the new test FAILS (whole youtube.com allowed).

- [ ] **Step 3: Implement** `pageKey` and `covers` with the same rules as Task 1 (`URL`, `searchParams.get("v")`); `blockedHost` uses `covers(s, url)`; snooze stays keyed by `webHost`.

- [ ] **Step 4: Run** `node --test "browser/*.test.mjs"` — Expected: all PASS.

- [ ] **Step 5: Commit** (once okayed) `feat(browser): Focus matches one page, not only a site`

### Task 4: Whole check

- [ ] `cargo clippy --all-targets` — no warnings.
- [ ] `cargo test` — all pass (560 + new).
- [ ] `node --test "browser/*.test.mjs"` — all pass.
- [ ] Try it: Start Focus Session, Mode Allow, paste a video link, pick "Allow this page", start; in Chrome the video plays, another video and the YouTube home go to the blocked page. The companion must be reloaded first (`chrome://extensions`, the procast companion's reload) to pick up `background.js`.
