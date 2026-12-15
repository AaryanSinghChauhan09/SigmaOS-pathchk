# SigmaOS-pathchk — Current Working & Connection Status

## Component

- **Name:** SigmaOS-pathchk
- **Description:** pathchk(1)-compatible file name validity checker
- **Manifest:** `COMPONENT.toml`
- **Agent rules:** `AGENTS.md`

## Working status

- Implementation: Rust crate (`src/lib.rs` + `src/main.rs`), real working code — no stubs.
- Verification gates: `cargo build`, `cargo test`, `cargo clippy -- -D warnings`, `cargo fmt --check`.
- Tests: AAA-pattern integration tests under `tests/`; output verified byte-identical against GNU `arch`.

## Contract

- Provides:  pathchk
- Depends on:
- Interconnect hook: `tools-sigmaos.sh`
