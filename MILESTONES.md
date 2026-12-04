# MILESTONES.md

Milestone roadmap for **`wkx`**. Agents should align tasks to the active milestone and check off deliverables (`[x]`) only after all verification gates pass.

---

## M0: Governance & Repository Hygiene

**Goal:** Establish project rules, milestone tracking, and clean-room/repository boundaries before writing application code.

### Deliverables
- [x] `.gitignore` excluding `research/`, `/target/`, `web/node_modules/`, `web/dist/`, `*.db*`, `.env*`, `.DS_Store`
- [x] `AGENTS.md` defining workspace boundaries, coding standards, KNX hardware safety rules, and agentic workflow
- [x] `MILESTONES.md` defining milestones, deliverables, and exit criteria

### Exit Criteria
- All governance files exist in repository root and `research/` remains untracked/ignored.

---

## M1: Workspace Foundation & Single-Binary Skeleton

**Goal:** Produce a compiling, runnable single binary (`wkx`) that initializes SQLite and serves an embedded Svelte 5 SPA plus `/api/v1/health`.

### Deliverables
- [x] Root `Cargo.toml` workspace with crates `wkx-knx`, `wkx-catalog`, `wkx-compiler`, `wkx-db`, `wkx-server`
- [x] `wkx-db` configured with `sqlx` (bundled SQLite), `PRAGMA foreign_keys = ON`, `PRAGMA journal_mode = WAL`, and initial migration
- [x] `web/` scaffolded with Svelte 5 + Vite + TypeScript outputting static SPA to `web/dist/`
- [x] `wkx-server` binary with `clap` CLI (`--bind`, `--db`, `--knx-gateway`), `axum`, `tracing`, `GET /api/v1/health`, and `rust-embed` serving `web/dist/` with SPA fallback
- [x] Integration test verifying health endpoint and SQLite migration on `sqlite::memory:`
- [x] Read-only KNXnet/IP discovery & plain tunneling probe (`discover` / `probe` CLI subcommands, `/api/v1/knx/discover`, `/api/v1/knx/test-connection`, and UI panel)

### Exit Criteria
- `npm run build` (in `web/`) + `cargo build --release` produces a single `wkx` executable that starts cleanly, creates/migrates `wkx.db`, and serves the Svelte 5 app and `/api/v1/health`.

---

## M2: Catalog & Project Importer (`wkx-catalog`)

**Goal:** Stream-parse KNX XML archives (`.knxprod`, `.knxproj`, `knx_master.xml`) and persist structured catalog and project data in SQLite.

### Deliverables
- [x] Domain newtypes (`IndividualAddress`, `GroupAddress`, `MaskVersion`, `DptId`) with validated parsing and formatting
- [x] Streaming `zip` + `quick-xml` parser for `knx_master.xml` (DPTs, Manufacturers, Mask Versions, default LoadProcedures)
- [x] Streaming parser for `.knxprod` (Hardware, ApplicationProgram `<Static>`, `<Dynamic>`, `<LoadProcedures>`, Translations)
- [x] Streaming parser for `.knxproj` (Topology, Devices, Parameter overrides, Group Addresses, ComObject bindings, password-protected ZIP support)
- [x] Explicit detection & flagging of `.NET` DCAs and legacy ETS plugins
- [x] SQLite persistence layer in `wkx-db` for master data, catalog applications, projects, topology, devices, parameters, group addresses, and links
- [x] Unit and integration tests using synthetic/anonymized XML fixtures

### Exit Criteria
- Importing `knx_master.xml`, `.knxprod`, and `.knxproj` populates SQLite accurately, detects DCAs/plugins, and passes all parser/DB tests.

---

## M3: Dynamic Evaluator & Memory Image Compiler (`wkx-compiler`)

**Goal:** Deterministically evaluate `<Dynamic>` product trees and compile System B (`07B0`) memory images offline with segment hashing.

### Deliverables
- [x] `<ParameterRef>` default + override resolution
- [x] `<choose>` / `<when test="...">` conditional evaluator (equality, inequality, comparisons, ranges/sets)
- [x] `<ModuleDef>` / `<Repeat>` channel expansion
- [x] `<ParameterCalculation>` expression evaluator
- [x] Active UI Schema output (grouped Channels/Blocks, types, constraints, enum choices) & Active ComObjects output
- [x] System B (`07B0`) memory image builder: parameter `CodeSegment`/`RelativeSegment` packing (bit offsets, widths, big-endian), Address Table, Association Table, Group Object Table
- [x] Per-segment hash calculation for dry-run diffs and partial download detection
- [ ] Golden-file tests verified against ETS6 packet/image ground truth (synthetic golden tests pass; live ETS6 wire-capture verification pending M4)

### Exit Criteria
- Compiled System B (`07B0`) memory images and tables match ETS6 reference captures byte-for-byte in golden tests.

---

## M4: KNXnet/IP & Commissioning Engine (`wkx-knx`)

**Goal:** Communicate reliably with a KNX/IP Tunneling gateway, drive the Load State Machine, and safely flash System B (`07B0`) devices.

### Deliverables
- [x] KNXnet/IP gateway discovery (`SEARCH_REQUEST` / `SEARCH_RESPONSE`) and Tunneling client (`CONNECT`, `CONNECTIONSTATE` heartbeat, `TUNNELING_REQUEST`/`ACK`, `DISCONNECT`; auto-reconnect pending M5)
- [x] cEMI frame codec (`L_Data.req`, `L_Data.con`, `L_Data.ind`)
- [x] Connection-oriented Transport Layer (`T_Connect`, `T_Disconnect`, `T_Data_Connected` 4-bit sequence numbers, `T_ACK`/`T_NAK`, retries/timeouts)
- [x] Management APCI services (`A_IndividualAddress_Read`/`Write`, `A_DeviceDescriptor_Read`, `A_PropertyValue_Read`/`Write`, `A_Memory_Read`/`Write`, `A_Restart`; `A_MemoryExtended_*` deferred)
- [x] Load State Machine & `<LoadProcedures>` executor (`LdCtrlCompareProp`, `LdCtrlUnload`, `LdCtrlLoad`, `LdCtrlRelSegment`, `LdCtrlWriteRelMem`, `LdCtrlWriteProp`, `LdCtrlLoadCompleted`, `LdCtrlRestart`)
- [x] Mandatory byte-for-byte read-back verification after writes
- [x] Live Bus Monitor broadcast stream of decoded group telegrams
- [x] Round-trip byte-vector unit tests for all protocol layers and mock-bus LSM tests

### Exit Criteria
- Can read device descriptor, assign an Individual Address, flash a System B (`07B0`) test device, and verify written memory byte-for-byte.

---

## M5: REST & WebSocket API (`wkx-server`)

**Goal:** Expose all catalog, project, schema, diff, commissioning, and bus monitor capabilities via a clean, scriptable HTTP/WS API.

### Deliverables
- [x] `POST /api/v1/catalog/import`, `GET /api/v1/catalog/products`
- [x] `POST /api/v1/projects/import`, `GET/POST /api/v1/projects`
- [x] CRUD endpoints for topology, devices, group addresses, and ComObject links
- [x] `GET /api/v1/devices/{id}/schema` (active evaluated parameter tree & ComObjects)
- [x] `PATCH /api/v1/devices/{id}/parameters` (validated against active schema)
- [x] `GET /api/v1/devices/{id}/diff` (dry-run segment & table diff preview)
- [x] `POST /api/v1/devices/{id}/commission` (`mode: "pa" | "partial" | "full"`, returns job ID) & `GET /api/v1/jobs/{id}`
- [x] `WS /ws` streaming live commissioning job progress and live Bus Monitor telegrams
- [x] API integration tests against in-memory SQLite

### Exit Criteria
- Full device reconfiguration and commissioning lifecycle can be scripted end-to-end via REST + WebSocket API calls.

---

## M6: Svelte 5 Web Interface (`web/`)

**Goal:** Provide a fast, intuitive browser UI embedded in the `wkx` binary for everyday KNX engineering and commissioning.

### Deliverables
- [x] Shared API & WebSocket client in `web/src/lib/api/`
- [x] Dashboard & Gateway setup (auto-discovery, manual IP/port, live bus status)
- [x] Topology & Device Explorer (Area/Line tree, sync status badges, DCA/plugin warning badges)
- [x] Dynamic Parameter Editor rendered from `/schema` with live conditional updates
- [x] Group Address tree & ComObject↔GA linking UI with DPT validation
- [x] Commissioning Panel (modified device queue, byte-diff preview, PA/partial/full download, live logs)
- [x] Live Bus Monitor view with GA name resolution, decoded DPT values, and filters

### Exit Criteria
- `npm run check && npm run build` passes cleanly and all core workflows work through the embedded Web UI.

---

## M7: GroupValue Write & Group Address Cross-Reference

**Goal:** Send typed `GroupValueWrite` telegrams on the KNX bus and inspect live values and per-device Where-Used cross-references across Group Addresses.

### Deliverables
- [x] Proper short (<=6-bit) vs full-byte `GroupValueWrite` NPDU encoder (`encode_group_write_npdu`)
- [x] `POST /api/v1/knx/group-write` & `GET /api/v1/projects/{project_id}/group-address-usages` endpoints
- [x] DPT encoder + interactive Write Value controls (1-bit ON/OFF + typed values) in `GroupAddressHistoryModal`
- [x] Live Value & Where-Used device cross-reference columns/drawer in `GroupAddressesView`

---

## M8: Bus Diagnostics & Device Tools

**Goal:** Add ETS-grade bus diagnostics and device lifecycle maintenance tools.

### Deliverables
- [x] Line Scan (enumerate responding physical addresses on a line and read descriptors/serial numbers)
- [x] Device Info readout (manufacturer, application version, LSM load states, run error flags)
- [x] Device Unload / Restart / Programming Mode scanner tools
- [x] Batch partial/full commissioning across multiple modified devices

---

## M9: ComObject Flag Overrides & Explicit Sending GA Toggle

**Goal:** Fine-grained communication object control matching ETS engineering workflows.

### Deliverables
- [x] Per-device ComObject flag overrides (`C, R, W, T, U, I`) persisted in SQLite and applied during compilation
- [x] Explicit Sending (`S`) toggle & badge when multiple Group Addresses are linked to a ComObject

---

## M10: Interactive Floor Plan Designer (UniFi-style)

**Goal:** Visual spatial floor-plan management for KNX installations instead of ETS6's tree-only building view.

### Deliverables
- [x] Upload floor plan images/SVGs/PDFs per project floor
- [x] Interactive canvas to place, move, and configure KNX device pins on the floor map
- [x] Live bus values, linked Group Addresses, and click-to-inspect directly from pins on the map

---

## M11: KNX Secure & Extended Protocol Coverage

**Goal:** Support KNX IP Secure, KNX Data Secure, and extended legacy/system mask coverage.

### Deliverables
- [ ] KNX IP Secure & KNX Data Secure (`.knxkeys` import, AES-128-CCM, FDSK & tool key management)
- [ ] System 7 (`0701`/`0705`) & System B (`07B0`) extended memory (`A_MemoryExtended_*`), line couplers (`091A` filter tables), legacy BCU1/BCU2 (`0012`/`0013`)
- [ ] `.knxproj` export for round-trip compatibility back into ETS
