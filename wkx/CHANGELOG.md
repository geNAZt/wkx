# Changelog

## 0.2.2

- Added 4 MiB chunked catalog upload endpoints (`POST /api/v1/catalog/import/init`, `chunk/{upload_id}`, `finish/{upload_id}`) and automatic browser chunking with live upload/import progress so large (>40 MiB) `.knxprod` files succeed reliably through reverse proxies and Home Assistant Ingress.
- Added scrollable warning container in the Import Wizard modal and updated the Vite dev proxy target to `127.0.0.1:8081`.

## 0.2.1

- Added streaming `.knxprod` parsing and SQLite persistence (`parse_knxprod_streaming` -> `save_knxprod_stream`) with disk-backed multipart/remote streaming up to 512 MiB so large (>40 MiB) catalog packages import cleanly without excessive memory usage.
- Added device application program version switching (`devices.application_program_id` override migration, `GET /api/v1/catalog/applications`, `PATCH /api/v1/devices/{id}` support, and a grouped searchable **Switch version** modal in the Device Inspector).

## 0.2.0

- Added support for importing legacy ETS2/ETS3 `.vd1`–`.vd5` and `.vd_` (`EX-IM`) product database files across `wkx-catalog`, `wkx-server` (REST API & CLI `import`/`compile`), and the Web UI Import Wizard, including automatic ZipCrypto decryption (`Orleander`, `Felidae`, or user-supplied password), CP1252/UTF-8 decoding, `s19_block` segments and `<LoadProcedures>` synthesis, bitfield parameter packing, and conditional `<Dynamic>` evaluation.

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
