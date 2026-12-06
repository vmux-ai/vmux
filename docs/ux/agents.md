# Agents

Vmux connects **any ACP-compatible AI agent** to your workspace in persistent, auditable Sessions without vendor lock-in.

![Agent Sessions with explicit tool approval controls in Vmux Desktop](/screenshots/agents-approval.png)

## Provider-Agnostic ACP Support

- Run Claude, Codex, Gemini, Mistral, GitHub Copilot, OpenCode, Goose, Cline, Cursor, Amp, Kiro, Ollama, or custom ACP agents.
- Choose different agents per Session or per Project; swap providers without changing workspace layout or history.

## Integrated Workspace Tools

- Connected agents can interact with workspace tools alongside the user: Projects, Browser (`browser_read_page`, navigation, scrolling), Knowledge (3-tier index/read/patch), Code Editor, Git, and Terminal.
- Tool actions and outputs render visibly in neighboring panes so every change stays inspectable in real time.

## Explicit Tool Approvals

- Sensitive operations—shell commands, file edits, folder creation, and state mutations—pause for explicit user approval with exact arguments visible before execution.
- Read-only Knowledge lookups run without interrupting the workflow.

## Persistent Sessions

- Sessions preserve full conversation history, tool call records, and working directory bindings across restarts.
- Users can resume prior Sessions for follow-ups or run parallel Sessions on independent tasks inside the same Project.

See [Knowledge](knowledge.md), [Projects and Sessions](workspace.md), and [Use cases](/use-cases).
