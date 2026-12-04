# Changelog

## 0.1.2

- Reading a device from the bus or completing a commissioning job now immediately refreshes the device's `Synced` status in the UI.

## 0.1.1

- Online Catalog now filters by active project devices by default and matches exact/wildcard order codes as well as shared family/series `.knxprod` packages.

## 0.1.0

- Initial Home Assistant Add-on scaffold with Supervisor Ingress support, `host_network` KNXnet/IP discovery/tunneling, multi-arch (`amd64` / `aarch64`) container build, bundled `Wkx.DcaHost` sidecar option, and persistent SQLite storage in `/data/wkx.db`.
