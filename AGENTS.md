# AGENTS.md

This file defines the architecture, coding standards, KNX hardware safety rules, and agentic collaboration workflow for **`wkx`**. Every agent working in this repository must follow these rules.

---

## 1. Project Overview & North Star

`wkx` is a single-binary, self-hosted **KNX engineering and commissioning web application + REST/WebSocket API**.

- **Goal:** Provide a clean, scriptable API and web UI to manage KNX projects, configure device parameters, manage group addresses, and commission KNX devices over KNXnet/IP without requiring ETS at runtime.
- **Stack:**
  - **Backend:** Rust workspace (`tokio`, `axum`, `sqlx` with bundled SQLite, `quick-xml`, `rust-embed`).
  - **Database:** Embedded SQLite (`wkx.db`) with automatic forward-only migrations—zero external database server.
  - **Frontend:** Svelte 5 + Vite + TypeScript SPA compiled to `web/dist/` and embedded into the Rust binary.
- **Distribution UX:** One binary, simple start (`./wkx --bind 0.0.0.0:8080 --db ./wkx.db`).

---

## 2. Workspace Architecture & Crate Boundaries

```text
wkx/
├── Cargo.toml
├── crates/
│   ├── wkx-knx/        # KNXnet/IP Tunneling & discovery, cEMI, Transport Layer, Mgmt APCI, LSM, LoadProcedures executor, Bus Monitor
│   ├── wkx-catalog/    # Streaming .knxprod, .knxproj & knx_master.xml parser (zip + quick-xml) + DCA/plugin detection
│   ├── wkx-compiler/   # <Dynamic> tree evaluator & memory image compiler (tables, parameter segments, segment hashes)
│   ├── wkx-db/         # SQLite persistence (sqlx bundled SQLite + embedded migrations in crates/wkx-db/migrations/)
│   └── wkx-server/     # Binary crate: CLI (clap), Axum REST/WS API, job runner, rust-embed static UI
├── web/                # Svelte 5 + Vite + TypeScript SPA (outputs to web/dist/)
└── research/           # Local-only, gitignored (e.g., Ets6Setup.exe, Wireshark captures)
```

### Strict Dependency Rule
- `wkx-knx`, `wkx-catalog`, and `wkx-compiler` are **pure domain/protocol libraries**. They **must never** depend on `wkx-db` or `wkx-server` (no Axum, HTTP, or SQLite dependencies).
- `wkx-db` may depend on domain types from `wkx-catalog` / `wkx-compiler` / `wkx-knx`, but never on `wkx-server`.
- `wkx-server` wires all crates together.

---

## 3. Coding Standards

### Rust
- **Edition & Toolchain:** Stable Rust, **edition 2024**.
- **Error Handling:**
  - **Never** use `.unwrap()` or `.expect()` outside `#[cfg(test)]` / test modules.
  - Library crates (`wkx-knx`, `wkx-catalog`, `wkx-compiler`, `wkx-db`) use `thiserror` for structured domain errors.
  - `wkx-server` maps errors into typed HTTP/JSON error responses (and may use `anyhow` at CLI/top-level startup boundaries).
- **Type Safety:** Use newtypes for KNX domain primitives (`IndividualAddress`, `GroupAddress`, `MaskVersion`, `DptId`) instead of bare integers or raw strings.
- **Binary Serialization:** Always use explicit big-endian encoding/decoding (`to_be_bytes` / `from_be_bytes`) for KNX frames, tables, and memory images. Document bit-offset and endianness assumptions.
- **XML Parsing:** Always use streaming XML parsing (`quick-xml`) for `.knxprod` and `.knxproj` files—never load multi-megabyte XML DOMs unconditionally into memory.
- **Observability:** Use structured `tracing` events with named fields (`tracing::info!`, `tracing::warn!`, etc.). Never use `println!` / `eprintln!` in library or server code (except CLI stdout help/output where appropriate).

### SQLite (`wkx-db`)
- All schema changes must be added as numbered, forward-only SQL migrations in `crates/wkx-db/migrations/`.
- Always enable `PRAGMA foreign_keys = ON;` and `PRAGMA journal_mode = WAL;` on connection/pool initialization.
- Never require an external database server or external migration CLI at runtime.

### Svelte 5 (`web/`)
- **Runes Only:** Use Svelte 5 runes (`$state`, `$derived`, `$effect`, `$props`, `$bindable`) exclusively. Do **not** use legacy Svelte 4 syntax (`export let`, `$:`).
- **TypeScript:** Strict TypeScript (`npm run check` must pass with zero errors/warnings).
- **API Client Separation:** Keep all HTTP/WebSocket calls isolated in `web/src/lib/api/` with shared TypeScript types matching `wkx-server` JSON DTOs.
- **Static SPA:** Build strictly as a static SPA (`web/dist/`) suitable for `rust-embed` with client-side SPA fallback routing.

---

## 4. KNX Hardware Safety & Clean-Room Rules

1. **Verify Before Writing:** Never write memory or properties to a physical KNX device without first reading and verifying its `MaskVersion` (`A_DeviceDescriptor_Read`) and executing the Load State Machine (`PID_LOAD_STATE_CONTROL`).
2. **Mandatory Read-Back Verification:** After writing memory chunks or property values during commissioning, read back and verify byte-for-byte integrity before marking a device as commissioned.
3. **Offline Compilation & Dry-Run Diffs:** Always support compiling device memory images offline and computing segment diffs (`GET /devices/{id}/diff`) before flashing live hardware.
4. **Explicit DCA/Plugin Detection:** Never silently ignore manufacturer `.NET` DCAs or legacy plugins inside `.knxprod` / `.knxproj` files. Detect them during import, record a flag, and surface clear warnings in both the API and UI.
5. **Clean-Room Rule:** Never commit, extract, decompile, reverse-engineer proprietary binaries, or bundle proprietary ETS assets into the repository. `research/` is strictly local and gitignored. Only use public KNX specifications, standard `.knxprod`/`.knxproj` XML structures, and clean-room packet observations.

---

## 5. Agentic Workflow & Collaboration Rules

1. **Orient First:** Always read `AGENTS.md` and `MILESTONES.md` before starting any task.
2. **Small, Vertical Slices:** Work in focused, testable increments aligned with the active milestone in `MILESTONES.md`. Update the corresponding checkboxes in `MILESTONES.md` when deliverables are completed and verified.
3. **Stay Scoped:** Do not perform unrelated refactors, rename public APIs unnecessarily, or add crates/npm packages without a clear need tied to the current milestone.
4. **Keep Contracts in Sync:** Whenever `wkx-server` request/response DTOs or WebSocket message schemas change, update `web/src/lib/api/` types in the same change.
5. **Required Verification Gate:** Before concluding any code change, run and verify all relevant checks pass:
   - `cargo fmt --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - In `web/` (whenever frontend files change): `npm run check && npm run build`
6. **Testing Standards:**
   - `wkx-knx`: Round-trip encode/decode byte-vector unit tests for KNXnet/IP packets, cEMI frames, TPCI, APCI, and state machine transitions.
   - `wkx-catalog` & `wkx-compiler`: Fixture and golden-file tests for `<Dynamic>` evaluation (`choose`/`when`, `ModuleDef`, `ParameterCalculation`) and compiled memory images.
   - `wkx-db` & `wkx-server`: Integration tests using in-memory SQLite (`sqlite::memory:`) covering migrations, CRUD, and API endpoints.
7. **Generic, Spec-Driven Fixes Only — No Special-Case Hacks:**
   - **Never** hardcode manufacturer-specific, plugin-specific, or test-fixture-specific control names, UI labels, method-name substrings, property/PID magic values, or `if/then` string-matching workarounds in runtime, host, shim, compiler, or server code.
   - Every fix must be generic and grounded in public KNX/ETS/WPF specifications (such as BAML `ConnectionId`, `x:Name`, `DataContext`, `ContentControl`, `Button.IsCancel`, standard ETS SDK contracts, and `.knxprod`/`.knxproj` XML semantics) so it works across arbitrary `.knxprod`, `.knxproj`, and `.etsapp` files without special-casing specific fixtures.
