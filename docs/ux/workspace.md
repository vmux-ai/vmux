# Projects, Spaces, and Sessions

Vmux separates persistent task state (**Projects** and **Sessions**) from on-screen arrangement (**Spaces**).

![Vmux Projects and Agent Sessions side by side in a Space](/screenshots/projects-sessions.png)

## Projects

- A **Project** groups related Sessions under a shared local directory or Git repository.
- Project management tools allow selecting an existing Project or proposing a local folder for a new Project, subject to explicit user approval.

## Sessions

- A **Session** is a persistent conversation with a chosen ACP agent scoped to a Project and working directory.
- Multiple Sessions inside the same Project can run different ACP providers independently.
- An active Session retains its own working directory even when the user switches Spaces or focuses other pages.

## Multi-Window Spaces

- A **Space** binds a set of Tabs and Split Panes to a Project/Profile context.
- Opening the same Space in a second window shares its name and Project context while keeping Tabs, Panes, and focus local to each window.

## Session Lifecycle: Archive, Delete, and Background Work

- **Archive** moves a Session into the Archived view without losing its history.
- **Delete** hides a provider Session from the active list; **Restore deleted** recovers it, even after reopening the Sessions page.
- Archive and delete operations continue to completion if the Sessions page closes while they are running.
- Closing a Session page does not stop its background conversation or child process; explicit task or process controls terminate execution.

## Profile Metadata Synchronization

- When Profile sync is enabled, users select individual Profiles whose names and identities synchronize across devices.
- Edits save locally before transfer; reconnecting resumes pending edits across restarts.
- A Profile awaiting conflict resolution never blocks synchronization of other selected Profiles.
- Re-enabling synchronization refreshes the remote Profile inventory. Conflict resolution activates only after the conflicting state is safely persisted locally; transient storage failures retain pending edits until a retry succeeds.

See [Knowledge](knowledge.md), [Bookmarks](bookmarks.md), and [Use cases](/use-cases).
