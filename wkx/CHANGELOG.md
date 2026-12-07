# Changelog

## 0.1.5

- Made view-level left panes (Devices topology tree, Group Addresses 3-level hierarchy, Floor Plan device palette, and Device Inspector parameter categories) collapsible to a slim vertical rail with persisted state in `localStorage`.

## 0.1.4

- Added remote Identify Device (`POST /api/v1/devices/{id}/identify`) and a Device Inspector button to blink a device's physical programming LED (`PID_PROGMODE`) for easier hardware identification.

## 0.1.3

- Hardened KNX management reads against intermittent bus timeouts by sending management frames with KNX System priority, retrying negative `L_Data.con` confirms, re-sending `T_Connect` before `seq=0` retries, and serializing live management sessions per gateway.

## 0.1.2

- Reading a device from the bus or completing a commissioning job now immediately refreshes the device's `Synced` status in the UI.

## 0.1.1

- Online Catalog now filters by active project devices by default and matches exact/wildcard order codes as well as shared family/series `.knxprod` packages.

## 0.1.0

- Initial Home Assistant Add-on scaffold with Supervisor Ingress support, `host_network` KNXnet/IP discovery/tunneling, multi-arch (`amd64` / `aarch64`) container build, bundled `Wkx.DcaHost` sidecar option, and persistent SQLite storage in `/data/wkx.db`.
