import http.server
import json
import os
import shlex
import sys
import threading

replies = {}
replied = threading.Condition()
printing = threading.Lock()


def last_prompt(items):
    for index in range(len(items) - 1, -1, -1):
        item = items[index]
        if item.get("type") == "message" and item.get("role") == "user":
            for part in item.get("content", []):
                if part.get("type") == "input_text" and not part["text"].startswith("<"):
                    answered = any(later.get("type", "").endswith("_output") for later in items[index:])
                    return part["text"], answered
    return "", False


def with_turn(prompt):
    for word in prompt.split():
        if word.endswith("/index.md"):
            directory = word.removesuffix("/index.md")
            try:
                data = [open(os.path.join(directory, name)).read() for name in ("round.md", "turn.md")]
            except OSError:
                return prompt
            return prompt + "\n" + "\n".join(data)
    return prompt


def access_of(prompt):
    # Codex asks the model for a title of a session's first prompt, which it quotes.
    if not prompt.startswith("Explore round "):
        return None
    for line in prompt.splitlines():
        if line.startswith("Explore review access: "):
            return line.removeprefix("Explore review access: ").strip()
    return None


def cli_command(tool, arguments):
    access = shlex.quote(arguments["review"])
    if tool == "list_threads":
        return f"reviewer-control list-threads --review {access}"
    if tool == "submit_question":
        body = shlex.quote(json.dumps(arguments["update"]))
        return f"reviewer-control submit-question --review {access} --json {body}"
    if tool == "submit_conclusion":
        body = shlex.quote(json.dumps({k: v for k, v in arguments.items() if k != "review"}))
        return f"reviewer-control submit-conclusion --review {access} --json {body}"
    raise ValueError(f"unsupported provider tool: {tool}")


def shell_call(tools, cmd, call_id):
    tool_names = {t.get("name") for t in tools if isinstance(t, dict)}
    if "exec_command" in tool_names:
        return {
            "type": "function_call",
            "id": f"fc_{call_id}",
            "call_id": f"call_{call_id}",
            "name": "exec_command",
            "arguments": json.dumps({"cmd": cmd}),
        }
    if "shell_command" in tool_names:
        return {
            "type": "function_call",
            "id": f"fc_{call_id}",
            "call_id": f"call_{call_id}",
            "name": "shell_command",
            "arguments": json.dumps({"command": cmd}),
        }
    script = (
        f'const sh = ALL_TOOLS.find(t => t.name === "exec_command" || t.name === "shell_command"); '
        f'const arg = sh && sh.name === "exec_command" ? {{cmd: {json.dumps(cmd)}}} : {{command: {json.dumps(cmd)}}}; '
        f'text(sh ? JSON.stringify(await tools[sh.name](arg)) : "shell-unavailable");'
    )
    return {
        "type": "custom_tool_call",
        "id": f"fc_{call_id}",
        "call_id": f"call_{call_id}",
        "name": "exec",
        "namespace": "functions",
        "input": script,
    }


def explore_reply(prompt, access):
    with printing:
        print(json.dumps({"access": access, "prompt": prompt}), flush=True)
    with replied:
        replied.wait_for(lambda: access in replies)
        return replies[access]


class Provider(http.server.BaseHTTPRequestHandler):
    calls = 0
    counting = threading.Lock()

    def log_message(self, *_args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        items = body.get("input", [])
        tools = body.get("tools", [])
        with type(self).counting:
            type(self).calls += 1
            call_id = type(self).calls
        prompt, answered = last_prompt(items)
        access = None if answered else access_of(with_turn(prompt))
        if answered:
            outputs = [item.get("output") for item in items if item.get("type", "").endswith("_output")]
            output = outputs[-1]
            if isinstance(output, list):
                output = "\n".join(part.get("text", "") for part in output)
            with printing:
                print(json.dumps({"prompt": prompt, "output": output}), flush=True)
        if access:
            reply = explore_reply(with_turn(prompt), access)
            cmd = cli_command(reply["tool"], {**reply["arguments"], "review": access})
            item = shell_call(tools, cmd, call_id)
        elif "call the reviewer" in prompt and not answered:
            cmd = cli_command("list_threads", {"review": "codex-daemon-probe"})
            item = shell_call(tools, cmd, call_id)
        else:
            item = {"id": f"message_{call_id}", "type": "message", "role": "assistant", "phase": "final_answer",
                    "content": [{"type": "output_text", "text": f"Answered: {prompt}", "annotations": []}]}
        response = {"id": f"response_{call_id}", "object": "response", "status": "completed", "output": [item],
                    "usage": {"input_tokens": 10, "input_tokens_details": {"cached_tokens": 4},
                              "output_tokens": 10, "total_tokens": 20}}
        events = [{"type": "response.created", "response": {**response, "status": "in_progress", "output": []}},
                  {"type": "response.output_item.done", "output_index": 0, "item": item},
                  {"type": "response.completed", "response": response}]
        try:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            for event in events:
                self.wfile.write(("data: " + json.dumps(event) + "\n\n").encode())
            self.wfile.flush()
        except OSError:
            # Codex gave up on the request, as when a turn is interrupted.
            pass


def serve():
    provider = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Provider)
    provider.daemon_threads = True
    with printing:
        print(provider.server_port, flush=True)
    provider.serve_forever()


threading.Thread(target=serve, daemon=True).start()
for line in sys.stdin:
    reply = json.loads(line)
    with replied:
        replies[reply["access"]] = reply
        replied.notify_all()
os._exit(0)
