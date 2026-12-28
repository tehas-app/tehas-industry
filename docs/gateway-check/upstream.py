# A fake OpenAI-compatible model server. The model name picks the answer.
import json, sys, time
from collections.abc import Mapping
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = sys.argv[2]

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, format: str, *args: object) -> None: pass
    def do_POST(self) -> None:
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with open(LOG, "a") as f:
            f.write(json.dumps({"path": self.path, "body": body}) + "\n")
        model = body.get("model", "")
        if "busy429" in model:
            return self.err(429, "slots busy", {"Retry-After": "7", "X-Upstream": "mesh"})
        if "busy503" in model:
            return self.err(503, "server overloaded", {"Retry-After": "3", "X-Upstream": "mesh"})
        usage = {"prompt_tokens": 11, "completion_tokens": 3, "total_tokens": 14,
                 "prompt_tokens_details": {"cached_tokens": 5}}
        if body.get("stream"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            def chunk(obj: Mapping[str, object]) -> None:
                data = ("data: " + json.dumps(obj) + "\n\n").encode()
                self.wfile.write(b"%x\r\n%s\r\n" % (len(data), data)); self.wfile.flush()
            base = {"id": "c1", "object": "chat.completion.chunk", "created": 1, "model": model}
            for i, word in enumerate(["one ", "two ", "three"]):
                chunk({**base, "choices": [{"index": 0, "delta": {"content": word}, "finish_reason": None}]})
                time.sleep(1.0)  # to see whether the proxy buffers
            chunk({**base, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})
            if (body.get("stream_options") or {}).get("include_usage") and "nousage" not in model:
                chunk({**base, "choices": [], "usage": usage})
            data = b"data: [DONE]\n\n"
            self.wfile.write(b"%x\r\n%s\r\n0\r\n\r\n" % (len(data), data)); self.wfile.flush()
            return
        out = {"id": "c1", "object": "chat.completion", "created": 1, "model": model,
               "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
               "usage": usage}
        self.send_json(200, out, {})
    def err(self, code: int, msg: str, headers: Mapping[str, str]) -> None:
        self.send_json(code, {"error": {"message": msg, "type": "server_busy", "code": code}}, headers)
    def send_json(self, code: int, obj: Mapping[str, object], headers: Mapping[str, str]) -> None:
        data = json.dumps(obj).encode()
        self.send_response(code)
        for k, v in headers.items(): self.send_header(k, v)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers(); self.wfile.write(data)

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
