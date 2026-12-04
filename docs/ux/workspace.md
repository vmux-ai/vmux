# Projects, Spaces, and Sessions

A Project keeps related work together. A Session is an agent conversation about a task. A Space is the workspace of pages you have on screen.

```mermaid
flowchart TD
    project["Project (Goal and Folder)"] --> sessionA["Session: Research"]
    project --> sessionB["Session: Review"]
    project --> space["Space (On-Screen Workspace)"]
    space --> stack["Tab Stack"]
    stack --> paneA["Pane: Browser"]
    stack --> paneB["Pane: Session"]
    stack --> paneC["Pane: Notes or Code"]
```

## Give a goal a home

For a Lisbon trip, keep flight and hotel Sessions in one Project. For a software fix, keep the implementation and review Sessions together. The project-management tools help select the Project and its working folder.

A new Project can use an ordinary local folder for its files. When you ask an agent to prepare one, it can suggest a location for you to approve. For software, select the repository you intend to change.

## Arrange the pages you need

Use a Space to keep Browser, a Session, and notes beside each other. Tabs retain arrangements; split panes let you compare pages without repeatedly switching between them.

The same Space can be viewed in another window. Its name and project context are shared; tabs, panes, and focus remain local to each window.

## Split work when it helps

Keep a small task in one Session. For a larger goal, give each Session a clear job: compare flights, compare hotels, or review a code change. Share the accepted result with the next Session when it needs that information.

Related Sessions can use different agents. An ongoing task keeps its own working folder when you move to another Space, so switching your view does not redirect its work.

## Return to the result

Open the Project's Sessions to continue a conversation or find a prior result. Keep reusable preferences and decisions in [Knowledge](knowledge.md), and useful websites in [Bookmarks](bookmarks.md).

Archive a Session to keep it in Archived. Deleting a provider Session hides it from the list; use Restore deleted to show it again, even after reopening Sessions. An archive or delete continues when you close the Sessions page.

Closing a page does not necessarily stop its background conversation or process. Use the task or process controls when you want the work to end.

## Continue selected Profile synchronization

When Profile sync is available, select the Profiles whose names you want to synchronize. Names save locally before transfer, and reconnecting continues pending edits after a restart. A Profile waiting for conflict resolution does not prevent other selected Profiles from syncing.

Turning synchronization back on refreshes the remote Profile list. Conflict resolution becomes available after the conflict is safely saved locally; a temporary storage failure keeps the pending work until a retry succeeds.

Try [Find and book a flight](book-a-flight.md) or [Fix a bug and make a PR](make-a-pr.md).
