"""Strict per-connection oracle. No proxies, external listeners or live settings."""
import base64
from collections import Counter
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import threading
import time

PATHS = ("/v1/messages", "/v1/responses", "/v1/chat/completions")
MODELS = ("group/primary", "group/light")
PHASES = ("probe", "tool", "answer", "cancel", "timeout")


def frames(protocol, phase):
    def event(name, data):
        return (f"event: {name}\n" if name else "") + "data: " + json.dumps(data, ensure_ascii=False) + "\n\n"

    def text(part):
        return [event("content_block_delta", {"delta": {"text": part}}),
                event("response.output_text.delta", {"delta": part}),
                event("", {"choices": [{"delta": {"content": part}}]})][protocol]

    end = ["event: message_stop\ndata: {}\n\n", "event: response.completed\ndata: {}\n\n",
           "data: [DONE]\n\n"][protocol]
    if phase == "tool":
        args = {"start_page": 1, "end_page": 1}
        call = dict(name="read_page_range", arguments=json.dumps(args))
        basic = dict(item_id="item", call_id="lookup", name=call["name"])
        return [
            event("content_block_delta", {"delta": {"thinking": "reason"}})
            + event("content_block_start", {"index": 1, "content_block":
                    dict(type="tool_use", id="lookup", name=call["name"], input=args)})
            + event("content_block_stop", {"index": 1}),
            event("response.reasoning_summary_text.delta", {"delta": "reason"})
            + event("response.function_call_arguments.delta", dict(basic, delta=call["arguments"]))
            + event("response.function_call_arguments.done", dict(basic, arguments=call["arguments"])),
            event("", {"choices": [{"delta": {"reasoning_content": "reason"}}]})
            + event("", {"choices": [{"delta": {"tool_calls": [dict(index=0, id="lookup", function=call)]}}]})
        ][protocol] + end
    if phase == "answer":
        return text("核对 [[cite:p1_") + text("b0]] [[cite:crop_patch]] [[cite:fake]]") + end
    return text("ready") + text("late") + end


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    verified = False

    def log_message(self, *_):
        pass

    def reply(self, data, mime="application/json"):
        body = data.encode()
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if mime == "text/event-stream":
            split = body.index(b"\n\n")+2
            self.wfile.write(body[:split])
            time.sleep(.12 if self.phase == "cancel" else .015)
            try:
                self.wfile.write(body[split:])
            except (BrokenPipeError, ConnectionResetError):
                assert self.phase == "cancel"
        else:
            self.wfile.write(body)

    def do_GET(self):
        if self.path == "/api/hello":
            assert not self.verified
            assert not (self.headers.get("Authorization") or self.headers.get("Cookie"))
            assert int(self.headers.get("Content-Length", 0)) == 0
            with self.server.lock:
                self.server.hello += 1
                first = self.server.hello == 1
            self.verified = not first
            self.reply(json.dumps(dict(name="impostor" if first else "magpie", version="offline")))
        else:
            assert self.verified and self.path == "/v1/models"
            self.server.catalogues += 1
            self.reply(json.dumps(dict(data=[dict(id=model, tool_call=True, modalities={"input": ["image", "text"]},
                                                  native_endpoints=["messages", "responses", "chat"]) for model in MODELS])))

    def do_POST(self):
        assert self.verified and self.path in PATHS
        self.verified = False
        raw = self.rfile.read(int(self.headers["Content-Length"])).decode()
        data = json.loads(raw)
        pair = (self.path, data["model"])
        assert pair[1] in MODELS and data["stream"] is True
        with self.server.lock:
            self.phase = PHASES[self.server.counts[pair]]
            self.server.counts[pair] += 1
        if self.phase == "timeout":
            self.connection.settimeout(55)
            assert not self.rfile.read(1), "client must close on timeout"
            self.server.closed.append(pair)
            self.close_connection = True
            return
        if self.phase != "cancel":
            p = PATHS.index(self.path)
            parts = [m for m in data.get("input", data.get("messages")) if m.get("role") == "user"]
            assert len(parts) == 1 + int(p == 0 and self.phase == "answer")
            item = parts[0]["content"][1]
            assert item["type"] == ("image", "input_image", "image_url")[p]
            encoded = item["source"]["data"] if p == 0 else (
                item["image_url"] if p == 1 else item["image_url"]["url"]).removeprefix("data:image/png;base64,")
            image = base64.b64decode(encoded, validate=True)
            assert image.startswith(b"\x89PNG\r\n\x1a\n")
            if self.phase == "probe":
                assert "synthetic calibration" in raw and image != self.server.crop and "DATA01" not in raw
            else:
                assert image == self.server.crop and "crop_patch" in raw and "check-23" in raw
                assert "DATA02" not in raw and "01.pdf" not in raw
                if self.phase == "tool":
                    assert data["tools"] and "read_page_range" in raw
                else:
                    assert not data.get("tools") and "DATA01" in raw and "lookup" in raw
                    assert ("tool_result", "function_call_output", '"role":"tool"')[p] in raw
        self.reply(frames(PATHS.index(self.path), self.phase), "text/event-stream")


class Server(ThreadingHTTPServer):
    daemon_threads = False

    def handle_error(self, request, client_address):
        self.errors.append(client_address[1])
        super().handle_error(request, client_address)


@contextmanager
def offline_reader():
    # A closed service cannot record accidental calls. Accept TCP but never
    # impersonate a gateway, and fail even on an unsolicited discovery.
    class Trap(BaseHTTPRequestHandler):
        def handle(self):
            self.server.connections.append(self.client_address[1])

    with Server(("127.0.0.1", 0), Trap) as s:
        s.connections, s.errors = [], []
        thread = threading.Thread(target=s.serve_forever)
        thread.start()
        try:
            yield f"127.0.0.1:{s.server_port}"
        finally:
            s.shutdown()
            thread.join()
    assert not s.connections and not s.errors, s.connections
    print("offline reader connections 0", flush=True)


@contextmanager
def loopback(root):
    with Server(("127.0.0.1", 0), Handler) as s:
        port = s.server_port
        assert port != 3425
        s.counts, s.errors, s.closed, s.lock = Counter(), [], [], threading.Lock()
        s.hello = s.catalogues = 0
        s.crop = (root / "1.png").read_bytes()
        worker = threading.Thread(target=s.serve_forever)
        worker.start()
        try:
            yield str(port)
        finally:
            s.shutdown()
            worker.join()
    pairs = {(p, m) for p in PATHS for m in MODELS}
    assert not s.errors and s.counts == Counter({k: 5 for k in pairs}), (s.errors, s.counts)
    assert s.catalogues == 1 and s.hello == 32 and set(s.closed) == pairs
    print("gateway", port, "hello", s.hello, "catalogues", s.catalogues, "posts", s.counts, flush=True)
