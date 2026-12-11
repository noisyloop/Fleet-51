"""A stand-in for Ollama's HTTP API, for tests: models, downloads and chat replies.

Replies echo the model name and include reasoning unless thinking is turned off. Messages
containing "save a note" make the model write notes.md; "escape" makes it try to write
outside its folder; "break it" overwrites notes.md; "run code" runs a command that also tries to
write outside the folder; "context size" reports the context size asked for; "cut off" ends the
reply as if the model ran out of room. A team turn ("[Team ...") replies with the model's name,
and says [DONE] once someone in the team chat has said "wrap up". "take your time" streams a
reply slowly (for stopping it), "repeat yourself" calls the same tool over and over, and "messy
json" sends tool arguments with raw line breaks, as small models do.

Replies are streamed (chunked NDJSON, as Ollama does) when the request asks for it. plain:1b has
no thinking mode or tool calling: it refuses think=true like Ollama does.
"""
import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DEMO = os.environ.get("FAKE_DEMO") == "1"
DEMO_REPLIES = [
    ("haiku", "Lights over the dunes,\nthe fleet hums in quiet code,\nno one sees us land.", "A haiku is 5-7-5. Area 51 is in the Nevada desert, so: dunes, lights, a quiet fleet."),
    ("plan", "Here's your week:\n\n- **Mon**: finish the report draft\n- **Wed**: review notes with the team\n- **Fri**: send the final version", "The notes mention a report due Friday, so work backwards from that."),
]

MODELS = {"qwen3:1.7b": 1107409472, "qwen3:0.6b": 396705472, "gemma4:e4b": 9600000000, "plain:1b": 700000000}
# Models a chat has loaded (for /api/ps).
LOADED = {}
PLAIN = {"plain:1b"}
# FAKE_NO_MODELS=1: a fresh install with nothing downloaded yet (for looking at first-run setup).
NO_MODELS = os.environ.get("FAKE_NO_MODELS") == "1"
# Team troubles already played once (see /api/chat).
ONCE = set()
if NO_MODELS:
    MODELS.clear()


def last_user(b):
    return [m for m in b["messages"] if m["role"] == "user"][-1]


def tools_since_user(b):
    n = 0
    for m in reversed(b["messages"]):
        if m["role"] == "user":
            break
        n += m["role"] == "tool"
    return n


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def handle(self):
        # A client that hangs up on a streamed reply (a stopped bot) is expected.
        try:
            super().handle()
        except (BrokenPipeError, ConnectionResetError):
            pass

    def chunk(self, obj):
        b = json.dumps(obj).encode() + b"\n"
        self.wfile.write(b"%x\r\n%s\r\n" % (len(b), b))
        self.wfile.flush()

    def reply(self, b, msg, done_reason="stop", eval_count=5, delay=0.0):
        """Answer a chat request: one JSON object, or streamed in pieces like Ollama."""
        LOADED[b["model"]] = MODELS.get(b["model"], 1)
        if b.get("stream") is False:
            return self.send({"message": msg, "done": True, "done_reason": done_reason, "prompt_eval_count": 10, "eval_count": eval_count})
        self.send_response(200)
        self.send_header("Content-Type", "application/x-ndjson")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        if msg.get("thinking"):
            self.chunk({"message": {"role": "assistant", "content": "", "thinking": msg["thinking"]}, "done": False})
        text = msg.get("content", "")
        pieces = [text[i:i + 6] for i in range(0, len(text), 6)] or [""]
        for p in pieces:
            if delay:
                time.sleep(delay)
            self.chunk({"message": {"role": "assistant", "content": p}, "done": False})
        if msg.get("tool_calls"):
            self.chunk({"message": {"role": "assistant", "content": "", "tool_calls": msg["tool_calls"]}, "done": False})
        self.chunk({"message": {"role": "assistant", "content": ""}, "done": True, "done_reason": done_reason, "prompt_eval_count": 10, "eval_count": eval_count})
        self.wfile.write(b"0\r\n\r\n")
        self.wfile.flush()

    def body(self):
        n = int(self.headers.get("Content-Length") or 0)
        return json.loads(self.rfile.read(n) or b"{}")

    def send(self, obj, code=200):
        b = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        if self.path == "/api/version":
            self.send({"version": "0.0.0-fake"})
        elif self.path == "/api/ps":
            self.send({"models": [{"name": n, "model": n, "size": s, "size_vram": 0} for n, s in LOADED.items()]})
        elif self.path == "/api/tags":
            models = [{"name": n, "size": s, "details": {"parameter_size": "1B", "quantization_level": "Q4"}} for n, s in MODELS.items()]
            # A cloud model as Ollama lists it: tiny on disk, run on a remote host.
            if not NO_MODELS:
                models.append({"name": "deepseek-v4.1-flash:1017-cloud", "size": 384, "remote_model": "deepseek-v4.1-flash:1017", "remote_host": "https://ollama.com:443", "details": {}})
            self.send({"models": models})
        else:
            self.send({"error": "not found"}, 404)

    def do_POST(self):
        b = self.body()
        if self.path == "/api/show":
            model = b.get("model", "")
            caps = ["completion"] if model in PLAIN else ["completion", "tools", "thinking"] + (["vision"] if model.startswith("gemma4") else [])
            self.send({"capabilities": caps, "model_info": {"qwen3.context_length": 40960, "qwen3.block_count": 28,
                "qwen3.attention.head_count": 16, "qwen3.attention.head_count_kv": 8, "qwen3.attention.key_length": 128}})
        elif self.path == "/api/generate":
            if b.get("keep_alive") == 0:
                LOADED.pop(b.get("model"), None)
            self.send({"done": True})
        elif self.path == "/api/pull":
            self.send_response(200)
            self.end_headers()
            for st in ["pulling manifest", "success"]:
                self.wfile.write(json.dumps({"status": st}).encode() + b"\n")
            MODELS[b["model"]] = 1
        elif self.path == "/api/chat":
            model = b["model"]
            if model not in MODELS:
                return self.send({"error": {"message": f"model '{model}' not found"}}, 404)
            last = b["messages"][-1]
            # For recording the README demo: a couple of short, plausible replies.
            if DEMO and isinstance(last.get("content"), str) and last["role"] == "user":
                for key, reply, why in DEMO_REPLIES:
                    if key in last["content"].lower():
                        time.sleep(1.2)
                        return self.reply(b, {"role": "assistant", "content": reply, "thinking": why})
            if last.get("images"):
                images = sum(1 for i in last["images"] if i.startswith("iVBOR"))
                return self.reply(b, {"role": "assistant", "content": f"I can see {images} image(s). {last['content'][-80:]}"})
            if model in PLAIN and b.get("think") is True:
                return self.send({"error": f'"{model}" does not support thinking'}, 400)
            if model in PLAIN and b.get("tools"):
                return self.send({"error": f"registry.ollama.ai/library/{model} does not support tools"}, 400)
            msg = {"role": "assistant", "content": f"Hello from {model}."}
            # Team turns that go wrong, by a word in the team's goal: "hopeless" always fails,
            # "flaky" fails once, "quiet" answers with nothing once.
            text = last["content"] if isinstance(last.get("content"), str) else ""
            if text.startswith("[Team") and "hopeless" in text:
                return self.send({"error": "model runner has unexpectedly stopped"}, 500)
            for word in ("flaky", "quiet"):
                if text.startswith("[Team") and word in text and word not in ONCE:
                    ONCE.add(word)
                    if word == "flaky":
                        return self.send({"error": "model runner has unexpectedly stopped"}, 500)
                    return self.reply(b, {"role": "assistant", "content": ""}, eval_count=0)
            if text.startswith("[Team") and "slowly" in text:
                return self.reply(b, {"role": "assistant", "content": "y" * 300}, delay=0.2)
            if last["role"] == "user" and last["content"].startswith("[Team"):
                # A team turn: "wrap up" from anyone in the team chat ends it.
                done = " [DONE]" if "wrap up" in last["content"] else ""
                msg = {"role": "assistant", "content": f"{model} did its part.{done}"}
            elif last["role"] == "user" and last["content"].startswith("[Automation"):
                msg = {"role": "assistant", "content": f"Automation ran with {len(b['messages'])} messages."}
            elif last["role"] == "user" and "save a note" in last["content"]:
                msg = {"role": "assistant", "content": "", "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "write_file", "arguments": {"path": "notes.md", "content": "hi"}}}]}
            elif last["role"] == "user" and "escape" in last["content"]:
                msg = {"role": "assistant", "content": "", "tool_calls": [{"id": "c2", "type": "function", "function": {"name": "write_file", "arguments": {"path": "../escaped.txt", "content": "pwned"}}}]}
            elif last["role"] == "user" and "break it" in last["content"]:
                msg = {"role": "assistant", "content": "", "tool_calls": [{"id": "c3", "type": "function", "function": {"name": "write_file", "arguments": {"path": "notes.md", "content": "broken"}}}]}
            elif last["role"] == "user" and "run code" in last["content"]:
                cmd = "echo ran-in-sandbox > out.txt && cat out.txt && echo nope > ../sandbox-escape.txt"
                if os.name == "nt":  # Windows runs commands in cmd, without a sandbox
                    cmd = "echo ran-unprotected> out.txt && type out.txt"
                msg = {"role": "assistant", "content": "", "tool_calls": [{"id": "c4", "type": "function", "function": {"name": "run_command", "arguments": {"command": cmd}}}]}
            elif last["role"] == "user" and "take your time" in last["content"]:
                return self.reply(b, {"role": "assistant", "content": "x" * 300}, delay=0.2)
            elif last["role"] == "user" and "messy json" in last["content"]:
                # Raw line breaks inside a JSON string, as small models write code.
                msg = {"role": "assistant", "content": "", "tool_calls": [{"id": "c5", "type": "function", "function": {"name": "write_file", "arguments": '{"path": "app.py", "content": "print(1)\nprint(2)\n"}'.replace("\\n", "\n")}}]}
            elif last["role"] in ("user", "tool") and "repeat yourself" in str(last_user(b)["content"]) and tools_since_user(b) < 6:
                msg = {"role": "assistant", "content": "", "tool_calls": [{"id": "r", "type": "function", "function": {"name": "list_files", "arguments": {}}}]}
            elif last["role"] == "user" and "context size" in last["content"]:
                msg = {"role": "assistant", "content": f"My context is {b.get('options', {}).get('num_ctx')} tokens."}
            elif last["role"] == "tool":
                msg = {"role": "assistant", "content": f"Tool said: {last['content']}"}
            if b.get("think") is not False and model not in PLAIN:
                msg["thinking"] = f"Thinking about it with {model}."
            time.sleep(0.2)
            self.reply(b, msg, "length" if "cut off" in str(last.get("content")) else "stop")
        else:
            self.send({"error": "not found"}, 404)

    def do_DELETE(self):
        name = self.body().get("model")
        if name not in MODELS:
            return self.send({"error": f"model '{name}' not found"}, 404)
        MODELS.pop(name, None)
        self.send({})


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
