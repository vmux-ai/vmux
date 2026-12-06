# Agents

Vmux connects **any ACP-compatible AI agent** to your workspace in persistent, auditable Sessions without vendor lock-in.

![Agent Sessions with explicit tool approval controls in Vmux Desktop](/screenshots/agents-approval.png)

## Provider-Agnostic ACP Support

Select an available agent for a new Session. Opening setup from Tools selects that agent without starting sign-in; an unfinished setup keeps its current agent and conversation. If it needs setup or sign-in, complete that first. Setup progress stays in the conversation. The normal composer remains visible with its message input and attachment control disabled until setup finishes; its send position offers Continue, Stop, or Resume as the current action. Choose 1. Connect to sign in through the provider page, or 2. Use an API key, then Continue. Press 1 or 2 to select a method. Confirmed choices appear as your messages in the conversation and remain visible when you return; an unfinished API-key response reopens at the same step. Provider sign-in opens a compact popup showing the site favicon and domain. Stop pauses active setup; Resume continues the current step. Then describe the result you want and the details that matter.

- Run Claude, Codex, Gemini, Mistral, GitHub Copilot, OpenCode, Goose, Cline, Cursor, Amp, Kiro, Ollama, or custom ACP agents.
- Choose different agents per Session or per Project; swap providers without changing workspace layout or history.

## Isolated development profiles

Fresh development profiles keep Codex, Claude Code, and Mistral Vibe configuration in their own tool home. Agent-provided environment overrides cannot redirect Codex or Claude Code configuration and credential directories to a personal directory. Their native credential-store behavior remains controlled by the provider CLI; Claude Code still uses macOS Keychain with a name derived from its isolated credential directory. Vibe stores its API key in an owner-only local file instead of the personal system keychain. Restarting the same profile retains its local state; another fresh profile starts separately. This development isolation does not change ordinary sign-in storage.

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
