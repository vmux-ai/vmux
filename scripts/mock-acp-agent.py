#!/usr/bin/env python3
"""Deterministic JSON-RPC 2.0 ACP mock agent for flake-free CI demo & E2E verification."""

import json
import sys


def respond(req_id, result):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": result}) + "\n")
    sys.stdout.flush()


def notify(method, params):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "method": method, "params": params}) + "\n")
    sys.stdout.flush()


def handle_message(msg):
    method = msg.get("method", "")
    req_id = msg.get("id")
    params = msg.get("params") or {}

    if method == "initialize":
        respond(
            req_id,
            {
                "protocolVersion": 1,
                "agentInfo": {"name": "vmux-mock-acp", "version": "1.0.0"},
                "agentCapabilities": {"loadSession": False},
            },
        )
    elif method == "session/new":
        respond(req_id, {"sessionId": "mock-session-1"})
    elif method == "session/prompt":
        session_id = params.get("sessionId", "mock-session-1")
        prompt_blocks = params.get("prompt") or []
        prompt_text = " ".join(
            block.get("text", "") for block in prompt_blocks if isinstance(block, dict)
        ).strip()
        summary = f"Completed deterministic verification for: {prompt_text[:120]}"
        notify(
            "session/update",
            {
                "sessionId": session_id,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": summary},
                },
            },
        )
        respond(req_id, {"stopReason": "end_turn"})
    elif method == "session/cancel":
        if req_id is not None:
            respond(req_id, {})
    elif req_id is not None:
        respond(req_id, {})


def self_test():
    import io

    captured = io.StringIO()
    orig_stdout = sys.stdout
    sys.stdout = captured
    try:
        handle_message({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})
        handle_message({"jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {}})
        handle_message(
            {
                "jsonrpc": "2.0",
                "id": 3,
                "method": "session/prompt",
                "params": {
                    "sessionId": "mock-session-1",
                    "prompt": [{"type": "text", "text": "Verify retry policy"}],
                },
            }
        )
    finally:
        sys.stdout = orig_stdout

    lines = [json.loads(line) for line in captured.getvalue().strip().splitlines()]
    assert len(lines) == 4, f"expected 4 frames, got {len(lines)}"
    assert lines[0]["result"]["agentInfo"]["name"] == "vmux-mock-acp"
    assert lines[1]["result"]["sessionId"] == "mock-session-1"
    assert lines[2]["method"] == "session/update"
    assert "Verify retry policy" in lines[2]["params"]["update"]["content"]["text"]
    assert lines[3]["result"]["stopReason"] == "end_turn"
    print("mock-acp-agent self-test passed (4 frames verified)")


def main():
    if "--self-test" in sys.argv:
        self_test()
        return
    for raw in sys.stdin:
        line = raw.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        handle_message(msg)


if __name__ == "__main__":
    main()
