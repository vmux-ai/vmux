# Start with Vmux

Vmux is **Browser + Agent + Harness** in one window. Start like Chrome—open a website, search, follow links, and use Back and Forward—then bring an ACP agent and the harness (notes, code editor, Git, terminal, and VMs) beside those pages whenever a task needs them.

```mermaid
flowchart LR
    browser["Browser (Live Chromium)"] --> workspace["One Vmux Workspace"]
    agent["Agent (Any ACP Agent)"] --> workspace
    harness["Harness (Editor, Terminal, Git, Notes, VM)"] --> workspace
    workspace --> results["Visible Results Side by Side"]
```

## Try a real task

Choose the result you want, then follow one example:

- [Find and book a flight](book-a-flight.md): compare flights, check the booking, and keep the confirmation.
- [Buy something](shopping.md): compare products against your needs and complete a purchase.
- [Cook dinner](cooking.md): use what you have, choose a recipe, and make a shopping list.
- [Fix a bug and make a PR](make-a-pr.md): reproduce a problem, review a code change, and share it.

Each example shows what to ask an agent, what to keep open, and what to check before moving on.

## Keep the work together

A **Project** keeps related work together. A **Session** is a conversation with an agent about a task. A **Space** is the workspace of pages you currently have on screen.

For a trip, one Project can have a flight Session and a hotel Session. For software, one Project can have a fix Session and a review Session. Keep a small task in one conversation; split a larger goal when parts can progress separately.

Use the project-management tools to choose the Project and arrange its work. If an agent needs a local folder for a new Project, it can suggest one for you to approve.

## Use the right tool for the next step

| What you want to do | Use |
|---|---|
| Open sites, compare sources, or fill a website form | [Browser](browser.md) |
| Keep useful sites available | Bookmark folders |
| Save preferences, a comparison, or a recipe for later | [Knowledge](knowledge.md) |
| Organize related work and conversations | [Projects and Sessions](workspace.md) |
| Ask an assistant to research or carry out a task | [Agents](agents.md) |
| Read or change local files | [Code and Git](code-and-git.md) |
| Inspect a branch, commit, or code diff | [Code and Git](code-and-git.md) |
| Run a command or follow its output | [Terminal](terminal.md) |

You can use these pages yourself, or ask a connected agent to use the corresponding tools. Its actions and results stay visible beside the conversation. Return to the same Session when you want to correct or extend the result.
