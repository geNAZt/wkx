# Home Assistant Add-on: wkx — KNX Engineering & Commissioning

`wkx` is a self-hosted KNX engineering, catalog, parameter editing, group address management, DCA runtime, and commissioning server designed to configure KNX installations without requiring ETS at runtime.

## Features

- Import `.knxprod` product catalogs, `.knxproj` projects, and `.etsapp` Device Configuration Apps (DCAs) directly from the browser.
- Inspect and edit device parameters offline, preview byte-for-byte memory image diffs, and commission devices over KNXnet/IP tunneling.
- Interactive Floor Plan designer, Bus Monitor, Group Value Read/Write, and online device diagnostics.
- Built-in Home Assistant **Ingress** UI (`wkx KNX` in the sidebar).

## Configuration

| Option | Default | Description |
| --- | --- | --- |
| `knx_gateway` | `""` | Optional default KNXnet/IP gateway `IP:PORT` (e.g. `192.168.1.10:3671`). |
| `enable_dca_host` | `true` | Starts the bundled `Wkx.DcaHost` sidecar so `.etsapp` plugins execute automatically when opened from device views. |
| `log_level` | `info` | Tracing verbosity (`trace`, `debug`, `info`, `warn`, `error`). |
| `port` | `8099` | HTTP listen port used by Home Assistant Ingress (`ingress_port: 8099`). Keep aligned with `ingress_port` if changed. |

## Networking (`host_network: true`)

This add-on uses `host_network: true` so KNXnet/IP UDP multicast discovery (`224.0.23.12:3671`) and tunneling communication work reliably on your LAN without NAT port-mapping issues.

## Persistence & Backups

- All catalogs, projects, device parameters, group addresses, commissioning history, and imported DCA archives are persisted in `/data/wkx.db` (SQLite WAL) inside the add-on's persistent `/data` volume and are automatically included in Home Assistant add-on backups.
- `/share` is mapped read-write (`share:rw`) so you can keep large `.knxprod` / `.knxproj` backups under `/share` if needed.
