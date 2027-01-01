"""The page for labeling visits by hand. Run: python3 training/label.py

Answers are saved in data/labels.json after every key, so it can be closed at any time.
Visits listed in data/recheck.json are asked again; the old answer stays until there is a new one.
The rules are in docs/labeling.md.
"""

import json
import threading
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

DATA = Path(__file__).parent.parent / "data"
PAGE = Path(__file__).with_name("label.html")
LABELS = {"study", "work", "relax", "life", "skip"}
PORT = 8765


def save(file, value):
    temp = file.with_suffix(".tmp")
    temp.write_text(json.dumps(value, indent=1))
    temp.chmod(0o600)
    temp.replace(file)  # whole or not at all


def make_server(data, port):
    visits = json.loads((data / "visits.json").read_text())
    ids = {str(v["id"]) for v in visits}
    file = data / "labels.json"
    labels = json.loads(file.read_text()) if file.exists() else {}
    recheck = data / "recheck.json"
    again = set(json.loads(recheck.read_text())) if recheck.exists() else set()
    lock = threading.Lock()

    class Handler(BaseHTTPRequestHandler):
        def reply(self, status, body=b"", kind="application/json"):
            self.send_response(status)
            self.send_header("Content-Type", f"{kind}; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

        def ours(self):
            # another website must not be able to read the visits by pointing its name at this computer
            return self.headers.get("Host") in {f"{h}:{self.server.server_port}" for h in ("127.0.0.1", "localhost")}

        def do_GET(self):
            if not self.ours():
                self.reply(403)
            elif self.path == "/":
                self.reply(200, PAGE.read_bytes(), "text/html")
            elif self.path == "/visits":
                # the group and the current rule stay out of the page, so they cannot sway the answer
                shown = [{k: x for k, x in v.items() if k not in ("group", "rule")} for v in visits]
                with lock:
                    known = {k: x for k, x in labels.items() if k not in again}
                    self.reply(200, json.dumps({"visits": shown, "labels": known}).encode())
            else:
                self.reply(404)

        def do_POST(self):
            # a browser does not let another website send this content type here
            if not self.ours() or self.headers.get("Content-Type") != "application/json":
                return self.reply(403)
            try:
                answer = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
                key, label = str(answer["id"]), answer["label"]
                good = key in ids and label in LABELS
            except (ValueError, KeyError, TypeError):
                good = False
            if not good:
                return self.reply(400)
            with lock:
                new = labels | {key: label}
                save(file, new)
                labels.update(new)
                if key in again:
                    save(recheck, sorted(again - {key}))
                    again.discard(key)
            self.reply(200, b"{}")

        def log_message(self, *args):
            pass

    return ThreadingHTTPServer(("127.0.0.1", port), Handler)


if __name__ == "__main__":
    server = make_server(DATA, PORT)
    url = f"http://127.0.0.1:{PORT}"
    print(f"Labeling at {url}. Press Ctrl+C here to stop.")
    webbrowser.open(url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
