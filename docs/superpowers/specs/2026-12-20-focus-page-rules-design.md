# Focus: rules for one page, not only a whole site

## Why

In Allow mode, pasting a YouTube video link into the Focus form lets all of youtube.com
through: the link is cut down to its domain the moment it becomes a token, and the browser
companion only ever compares domains. The user wants to allow just that video. More generally:
more control inside the existing Block and Allow modes.

## Goals

- A pasted link to one page can become a rule for that page (and the pages under it), in both
  modes: "Allow this page" lets only it through; "Block this page" keeps only it out.
- The user picks, per link: this page, or the whole site.
- A YouTube video rule follows the video, not the URL's noise: timestamps, playlists, share
  tracking and the mobile site don't break it; another video doesn't match it.

## Non-goals

- Focus categories, Screen Time and its dashboard stay domain-only.
- Snooze on the blocked page still lets the whole site through for its minutes.
- A playlist rule that also allows the videos played from it.

## Approaches

- **A. The menu offers both (picked).** A typed link with a path shows two rows at the top of
  the Block/Allow menu: "Allow this page" and "Allow all of <site>". Nothing changes for links
  without a path.
- B. Any link with a path is that page only. Less to build, but changes what pasting a deep
  link does today (Block `reddit.com/r/rust` would stop blocking the rest of Reddit).
- C. A separate "Pages" field in the form. Two fields for one idea; dropped.

## Design

- **Rule text.** A site rule is `host` (whole site, as today) or `host/path` (that page and the
  ones under it). Paths are lower-case, with no trailing slash, query or fragment. A YouTube
  video is the one exception that keeps its query: `youtube.com/watch?v=<id>`, also for
  `youtu.be/<id>`, `m.youtube.com/watch?...` and any extra parameters (`t`, `list`, `si`, ...).
  `focus::norm_page` makes this text; `Session::new` uses it for sites, so old sessions (bare
  domains) read the same.
- **Matching.** A host rule matches the host and its subdomains (as today). A page rule
  matches when the visited URL, made into the same text, has the rule's host (or a subdomain)
  and its path equals the rule's path or continues it after a `/`. The same rule lives in
  `focus.rs` (launcher's own Open check) and `browser/background.js` (every tab navigation,
  including YouTube's in-page moves between videos).
- **Menu.** `typed_pick` keeps the path, so a pasted link is a `site:host/path` token. When it
  has one, `site_lead` adds a second always-shown row with the bare `site:host`. Page tokens
  show a link glyph.
- **Typed answers** (Start Focus with arguments, Edit Focus Session): a link with a path is a
  page rule, as typed.

## Left to the builder

Labels' exact words, the link glyph, test layout.
