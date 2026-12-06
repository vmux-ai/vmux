# Browser

Vmux includes a native **Chromium browser** integrated directly into its split-pane workspace.

![Live Chromium browser beside Workspace Notes in Vmux Desktop](/screenshots/browser-shared.png)

## Real Chromium Panes

- Full Chromium rendering with URL/search bar, reload, cookies/sign-in, and standard web compatibility.
- Independent Back/Forward history per split pane.
- Side-by-side placement beside Sessions, Knowledge notes, Code Editor, or Terminal without leaving the window.

## Shared Page Context and Agent Tools

- Connected ACP agents can navigate to URLs, inspect live DOM/page content (`browser_read_page`), and scroll visible panes in real time.
- Users remain in full control of interactive steps such as logins, checkouts, and final form submissions inside their own Chromium pane.

## Address-Bar Agent Toolbar

- Built-in toolbar menu next to the Bookmark button exposes one-click `feature.ron` page workflows (such as `/note`) with selectable tool permissions.
- Page workflows can run against the active page and write structured outputs straight into [Knowledge](knowledge.md).

## Web vs. Native Vmux Pages

- External websites run as isolated Chromium web content.
- Internal workspace tools (`vmux://projects/`, `vmux://sessions/`, `vmux://terminal/`, `vmux://knowledge/`, `vmux://vm/...`) run as native workspace pages in the same layout engine.

See [Bookmarks](bookmarks.md), [Knowledge](knowledge.md), and [Use cases](/use-cases).
