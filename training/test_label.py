"""Run: python3 training/test_label.py"""

import json
import tempfile
import threading
import urllib.error
import urllib.request
from pathlib import Path

from label import make_server


def call(url, body=None, **headers):
    data = None if body is None else json.dumps(body).encode()
    try:
        with urllib.request.urlopen(urllib.request.Request(url, data, headers)) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, b""


with tempfile.TemporaryDirectory() as folder:
    data = Path(folder)
    (data / "visits.json").write_text(json.dumps([{"id": 7, "title": "A", "group": "random", "rule": "work"}]))
    server = make_server(data, 0)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}"
    kind = {"Content-Type": "application/json"}

    assert call(url + "/")[0] == 200
    assert json.loads(call(url + "/visits")[1]) == {"visits": [{"id": 7, "title": "A"}], "labels": {}}
    assert call(url + "/visits", Host="evil.example")[0] == 403
    assert call(url + "/label", {"id": 7, "label": "work"}, **{"Content-Type": "text/plain"})[0] == 403
    assert call(url + "/label", {"id": 8, "label": "work"}, **kind)[0] == 400
    assert call(url + "/label", {"id": 7, "label": "private"}, **kind)[0] == 400
    assert call(url + "/label", {"id": 7, "label": []}, **kind)[0] == 400
    assert not (data / "labels.json").exists()
    # a second answer replaces the first, and both survive a restart
    for label in ("work", "study"):
        assert call(url + "/label", {"id": 7, "label": label}, **kind)[0] == 200
    server.shutdown()
    server.server_close()
    assert json.loads((data / "labels.json").read_text()) == {"7": "study"}
    # a visit to recheck looks unlabeled until it is answered, and its old answer is kept until then
    (data / "recheck.json").write_text('["7"]')
    server = make_server(data, 0)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}"
    assert json.loads(call(url + "/visits")[1])["labels"] == {}
    assert json.loads((data / "labels.json").read_text()) == {"7": "study"}
    assert call(url + "/label", {"id": 7, "label": "life"}, **kind)[0] == 200
    assert json.loads(call(url + "/visits")[1])["labels"] == {"7": "life"}
    assert json.loads((data / "recheck.json").read_text()) == []
    server.shutdown()
    server.server_close()
    make_server(data, 0).server_close()
print("ok")
