#!/usr/bin/env bash
set -euo pipefail

OPTIONS_FILE="/data/options.json"

PORT="${WKX_PORT:-8099}"
KNX_GATEWAY="${WKX_KNX_GATEWAY:-}"
ENABLE_DCA_HOST="${WKX_ENABLE_DCA_HOST:-true}"
LOG_LEVEL="${WKX_LOG_LEVEL:-info}"

if [[ -f "${OPTIONS_FILE}" ]]; then
  PORT="$(jq -r '.port // 8099' "${OPTIONS_FILE}")"
  KNX_GATEWAY="$(jq -r '.knx_gateway // ""' "${OPTIONS_FILE}")"
  ENABLE_DCA_HOST="$(jq -r 'if .enable_dca_host == false then "false" else "true" end' "${OPTIONS_FILE}")"
  LOG_LEVEL="$(jq -r '.log_level // "info"' "${OPTIONS_FILE}")"
fi

mkdir -p /data /data/dca-settings /data/dca-registry

export HOME="/data"
export WKX_BIND="0.0.0.0:${PORT}"
export WKX_DB="${WKX_DB:-/data/wkx.db}"
export RUST_LOG="${LOG_LEVEL}"

args=(--bind "${WKX_BIND}" --db "${WKX_DB}")
if [[ -n "${KNX_GATEWAY}" && "${KNX_GATEWAY}" != "null" ]]; then
  export WKX_KNX_GATEWAY="${KNX_GATEWAY}"
  args+=(--knx-gateway "${KNX_GATEWAY}")
fi

echo "[wkx-addon] Starting wkx on ${WKX_BIND} (db=${WKX_DB}, log_level=${LOG_LEVEL})"

WKX_PID=""
DCA_PID=""

shutdown() {
  echo "[wkx-addon] Shutting down..."
  if [[ -n "${DCA_PID}" ]] && kill -0 "${DCA_PID}" 2>/dev/null; then
    kill -TERM "${DCA_PID}" 2>/dev/null || true
  fi
  if [[ -n "${WKX_PID}" ]] && kill -0 "${WKX_PID}" 2>/dev/null; then
    kill -TERM "${WKX_PID}" 2>/dev/null || true
  fi
  wait || true
}

trap shutdown SIGTERM SIGINT

/usr/local/bin/wkx "${args[@]}" &
WKX_PID="$!"

ready=0
for _ in $(seq 1 30); do
  if curl -sf "http://127.0.0.1:${PORT}/api/v1/health" >/dev/null 2>&1; then
    ready=1
    break
  fi
  if ! kill -0 "${WKX_PID}" 2>/dev/null; then
    echo "[wkx-addon] wkx exited before becoming healthy" >&2
    wait "${WKX_PID}"
  fi
  sleep 1
done

if [[ "${ready}" -eq 1 && "${ENABLE_DCA_HOST}" == "true" && -x /opt/wkx/dca-host/Wkx.DcaHost ]]; then
  echo "[wkx-addon] Starting Wkx.DcaHost sidecar against http://127.0.0.1:${PORT}"
  /opt/wkx/dca-host/Wkx.DcaHost --server "http://127.0.0.1:${PORT}" &
  DCA_PID="$!"
fi

wait "${WKX_PID}"
exit_code=$?
shutdown
exit "${exit_code}"
