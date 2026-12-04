#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> 1. Building Wkx.DcaHost (with host shims) & running self-test"
dotnet build dca-host/Wkx.DcaHost/Wkx.DcaHost.csproj -warnaserror
dotnet run --no-build --project dca-host/Wkx.DcaHost -- --self-test

if [[ -f "research/SCN-DA64x-04_MDT_DCA_v4_0_0_0.etsapp" ]]; then
  echo "==> 1b. Verifying MDT DALI DCA usability (--verify-ui)"
  dotnet run --no-build --project dca-host/Wkx.DcaHost -- --verify-ui research/SCN-DA64x-04_MDT_DCA_v4_0_0_0.etsapp
  echo "==> 1c. Exercising MDT DALI DCA interactive UI (--exercise-ui)"
  dotnet run --no-build --project dca-host/Wkx.DcaHost -- --exercise-ui research/SCN-DA64x-04_MDT_DCA_v4_0_0_0.etsapp
fi

if [[ ! -x "./target/release/wkx" ]]; then
  echo "==> Building release binary ./target/release/wkx"
  cargo build --release
fi

TMP_DIR="$(mktemp -d /tmp/wkx-e2e-XXXXXX)"
export WKX_DB="$TMP_DIR/wkx.db"
export WKX_PORT="${WKX_E2E_PORT:-18091}"
export WKX_BIND="127.0.0.1:${WKX_PORT}"
PC_PORT="${WKX_PC_PORT:-18099}"
PC_PID=""

cleanup() {
  local rc=$?
  echo "==> Cleaning up process-compose & temp DB"
  if [[ -n "$PC_PID" ]]; then
    process-compose down --port "$PC_PORT" >/dev/null 2>&1 || true
    wait "$PC_PID" 2>/dev/null || kill "$PC_PID" 2>/dev/null || true
  fi
  rm -rf "$TMP_DIR"
  exit "$rc"
}
trap cleanup EXIT INT TERM

echo "==> 2. Starting wkx-server + dca-host via process-compose (${WKX_BIND}, PC port ${PC_PORT})"
process-compose up -f process-compose.yaml --tui=false --port "$PC_PORT" >"$TMP_DIR/pc.log" 2>&1 &
PC_PID=$!

echo "==> 3. Running live REST + WebSocket DCA bridge verification"
WKX_BIND="$WKX_BIND" python3 - <<'PY'
import base64
import hashlib
import io
import json
import os
import socket
import struct
import time
import urllib.error
import urllib.request
import zipfile

BASE_URL = f"http://{os.environ['WKX_BIND']}"
HOST, PORT_STR = os.environ["WKX_BIND"].split(":")
PORT = int(PORT_STR)


def req_json(method, path, payload=None):
    data = json.dumps(payload).encode() if payload is not None else None
    headers = {"Content-Type": "application/json"} if payload is not None else {}
    req = urllib.request.Request(BASE_URL + path, data=data, headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=5) as resp:
        raw = resp.read()
        return json.loads(raw) if raw else None


def upload_multipart(path, field_name, filename, content_bytes):
    boundary = "----wkxE2eBoundary7f3a"
    body = (
        f"--{boundary}\r\n"
        f'Content-Disposition: form-data; name="{field_name}"; filename="{filename}"\r\n'
        f"Content-Type: application/zip\r\n\r\n"
    ).encode() + content_bytes + f"\r\n--{boundary}--\r\n".encode()
    req = urllib.request.Request(
        BASE_URL + path,
        data=body,
        headers={"Content-Type": f"multipart/form-data; boundary={boundary}"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        return json.loads(resp.read())


# 1. Wait for /api/v1/health
for _ in range(50):
    try:
        health = req_json("GET", "/api/v1/health")
        if health and health.get("status") == "ok":
            break
    except Exception:
        pass
    time.sleep(0.2)
else:
    raise RuntimeError("wkx-server failed readiness check")
print("[e2e] /api/v1/health OK")

# 2. Create project + fetch default line + create device
proj = req_json("POST", "/api/v1/projects", {"name": "E2E DCA Project"})
proj_id = proj["id"]
topo = req_json("GET", f"/api/v1/projects/{proj_id}/topology")
line_id = topo["lines"][0]["id"]
dev = req_json(
    "POST",
    f"/api/v1/projects/{proj_id}/devices",
    {
        "line_id": line_id,
        "individual_address": "1.1.77",
        "name": "E2E Test DCA Device",
    },
)
dev_id = dev["id"]
print(f"[e2e] Created project={proj_id}, device={dev_id}")

# 3. Upload synthetic .etsapp ZIP
buf = io.BytesIO()
with zipfile.ZipFile(buf, "w") as zf:
    zf.writestr(
        "AddInManifest.xml",
        '<?xml version="1.0" encoding="utf-8"?>'
        '<Knxapp AppId="M-E2E-TEST" AddInAssembly="MissingE2E.dll">'
        '<DisplayNames><DisplayName LanguageId="en-US" Name="E2E DCA App" /></DisplayNames>'
        "</Knxapp>",
    )
imported = upload_multipart("/api/v1/dca/import", "file", "e2e.etsapp", buf.getvalue())
assert imported["app_id"] == "M-E2E-TEST"
print(f"[e2e] Imported .etsapp app_id={imported['app_id']}")

# 4. Create DCA session & wait for process-compose's dca-host to auto-attach
sess = req_json("POST", f"/api/v1/devices/{dev_id}/dca/session", {"app_id": "M-E2E-TEST"})
session_id = sess["session_id"]

for _ in range(50):
    sessions = req_json("GET", "/api/v1/dca/sessions")
    match = next((s for s in sessions if s["session_id"] == session_id), None)
    if match and match["host_connected"]:
        break
    time.sleep(0.25)
else:
    raise RuntimeError(f"dca-host did not auto-attach to session {session_id}")
print(f"[e2e] dca-host auto-attached to session={session_id}")


# 5. Minimal RFC 6455 WebSocket client (stdlib only)
class WsClient:
    def __init__(self, host, port, path):
        self.sock = socket.create_connection((host, port), timeout=10)
        key = base64.b64encode(os.urandom(16)).decode()
        handshake = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n\r\n"
        )
        self.sock.sendall(handshake.encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise RuntimeError("WebSocket handshake closed")
            buf += chunk
        header_end = buf.index(b"\r\n\r\n") + 4
        if b"101 Switching Protocols" not in buf[:header_end]:
            raise RuntimeError(f"WebSocket handshake failed: {buf[:header_end]!r}")
        self.extra = buf[header_end:]

    def _recv_exact(self, n):
        out = bytearray()
        if self.extra:
            take = min(n, len(self.extra))
            out.extend(self.extra[:take])
            self.extra = self.extra[take:]
        while len(out) < n:
            chunk = self.sock.recv(n - len(out))
            if not chunk:
                raise EOFError("WebSocket closed unexpectedly")
            out.extend(chunk)
        return bytes(out)

    def recv_text(self):
        while True:
            b1, b2 = self._recv_exact(2)
            opcode = b1 & 0x0F
            length = b2 & 0x7F
            if length == 126:
                (length,) = struct.unpack("!H", self._recv_exact(2))
            elif length == 127:
                (length,) = struct.unpack("!Q", self._recv_exact(8))
            if b2 & 0x80:
                mask = self._recv_exact(4)
                raw = bytes(b ^ mask[i % 4] for i, b in enumerate(self._recv_exact(length)))
            else:
                raw = self._recv_exact(length)
            if opcode == 0x8:
                raise EOFError("WebSocket close frame")
            if opcode == 0x9:  # ping -> pong
                self._send_frame(0xA, raw)
                continue
            if opcode == 0x1:
                return raw.decode("utf-8")

    def _send_frame(self, opcode, data_bytes):
        mask = os.urandom(4)
        n = len(data_bytes)
        header = bytearray([0x80 | opcode])
        if n < 126:
            header.append(0x80 | n)
        elif n < 65536:
            header.append(0x80 | 126)
            header.extend(struct.pack("!H", n))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack("!Q", n))
        header.extend(mask)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(data_bytes))
        self.sock.sendall(bytes(header) + masked)

    def send_text(self, text):
        self._send_frame(0x1, text.encode("utf-8"))

    def close(self):
        try:
            self._send_frame(0x8, b"")
        except Exception:
            pass
        self.sock.close()


def find_node(node, kind, text_substr):
    if node.get("kind") == kind and text_substr in (node.get("text") or ""):
        return node
    for child in node.get("children") or []:
        found = find_node(child, kind, text_substr)
        if found:
            return found
    return None


ws = WsClient(HOST, PORT, f"/api/v1/dca/ws/browser/{session_id}")
try:
    ui_tree = None
    for _ in range(20):
        msg = json.loads(ws.recv_text())
        if msg.get("type") == "ui_tree":
            ui_tree = msg["root"]
            break
    assert ui_tree is not None, "Did not receive initial ui_tree"

    save_btn = find_node(ui_tree, "button", "Save Binary Blob")
    assert save_btn is not None, "Could not find 'Save Binary Blob' button in virtual UI tree"
    print(f"[e2e] Received initial ui_tree; clicking button id={save_btn['id']}")

    ws.send_text(json.dumps({"type": "event", "node_id": save_btn["id"], "event": "click"}))

    saved_confirmed = False
    for _ in range(15):
        msg = json.loads(ws.recv_text())
        if msg.get("type") == "ui_tree":
            if find_node(msg["root"], "label", "Saved 'DaliConfig'"):
                saved_confirmed = True
                break
    assert saved_confirmed, "Did not observe Saved 'DaliConfig' confirmation in updated ui_tree"

    ws.send_text(json.dumps({"type": "resync"}))
    resync_seen = False
    for _ in range(10):
        msg = json.loads(ws.recv_text())
        if msg.get("type") == "ui_tree":
            resync_seen = True
            break
    assert resync_seen, "Did not receive ui_tree after resync request"
finally:
    ws.close()

# 6. Verify binary blob persisted in SQLite via REST API
blob = req_json("GET", f"/api/v1/devices/{dev_id}/binary-data/DaliConfig")
assert blob["data_base64"] == "AQIDBA==", f"Unexpected blob payload: {blob}"
print("[e2e] Verified BinaryData round-trip (WS click -> .NET host -> REST PUT -> SQLite = AQIDBA==)")
print("==> ALL E2E DCA BRIDGE CHECKS PASSED!")
PY
