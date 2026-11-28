# icexiv-data

Backend-independent Final Fantasy XIV data library and extraction CLI. It
parses game files, reads SqPack entries, prepares render-facing model/material
data and runs the CPU-side VFX data path without depending on XIV Companion, a
UI framework, a GPU backend, a browser, an async runtime, or a network client.

## Layout

One crate, one `src/`:

```text
src/                  library
src/bin/icexiv-data.rs  native CLI (requires the game-data feature)
```

| Path | Responsibility |
| --- | --- |
| `storage/` | `Resource` abstractions, memory resources, SqPack routing and entry reads |
| `formats/` | byte-to-structure codecs: MDL, Havok, AVFX, STM, TEX, IMC, EQP |
| `chara/` | character models, assembly, customization and racial scaling |
| `assets/` | render-facing `ModelData` preparation and cross-format loaders |
| `catalog/` | collection, craft, furniture and game-data export |

`assets/loaders` exposes a small unconditional surface (shared model re-exports
and texture-array paths). Everything that needs Physis-backed game data lives in
its `game_data` submodule, gated once and re-exported, so
`assets::loaders::*` keeps the same surface in both configurations.

Historical root re-exports (`icexiv_data::model`, `::weapon_models`,
`::staining`, `::animation`, etc.) remain available for consumers that prefer
flat imports; `game-data` modules keep their feature gates.

## Boundaries

- Parsers consume bytes; they do not open files, start servers or touch a GPU.
- Resource loaders consume a sync `Resource` or `AsyncGameResource`.
- Exporters write to a caller-owned `std::io::Write`.
- Applications own browser handles, permissions, HTTP/Range delivery, caching,
  progress reporting, scheduling and GPU rendering.

With `game-data`, `resource::MemoryResource` works without a filesystem on
native and WASM. `resource::Resource` and `SqPackResource` expose the
synchronous resource API. `resource::AsyncGameResource` supports browser/network
implementations without imposing `Send` on browser futures. `read_optional`
returns `None` only for confirmed absence, never for permission or decoding
failures.

`sqpack::read_entry` accepts a `Read + Seek` DAT reader and offset, including an
entry-relative byte window at offset zero. It does not implement asynchronous
Range fetching or infer a complete window size.
`sqpack_index_candidates_for_path` provides index/index2 routing separately from
storage access.

## Features

- `default`: DTOs and byte-based parsers. No game installation is required.
- `game-data`: Physis-backed resources, model/material preparation, character
  assembly, Havok/SqPack handling, native filesystem exports and the CLI.
- `wasm`: wasm-bindgen/tsify DTO annotations. It does not select a JavaScript
  resource backend or make the native CLI runnable in browsers.

Filesystem convenience exports in `game_data` are native-only; WASM consumers
use the `*_from_resource` variants.

## Build and test

### Nix

```sh
nix develop
just check-all
just cli --help
just build
```

The locked flake provides Rust/Cargo, rustfmt, clippy, rust-analyzer, rust-src,
the `wasm32-unknown-unknown` standard library and `just`, without the Companion
checkout or a UI/GPU toolchain. Git and Python are included for repository and
upstream verification work. For direnv, install direnv + nix-direnv and run
`direnv allow`; `.envrc` uses this flake and `.direnv` is ignored.

```sh
nix build          # result/bin/icexiv-data
nix run . -- --help
nix flake check    # CLI, format, native/tests, minimal, WASM
nix fmt            # format flake.nix
```

Nix sandbox tests retain the included JSON golden fixtures. Installed-game tests
remain ignored; these commands do not start a server or access a GPU. Native and
WASM dependency artifacts are cached separately. `flake.lock` pins the toolchain
inputs; update them deliberately with `nix flake update`.

### Cargo

```sh
cargo check --all-targets --features game-data
cargo test --features game-data
cargo check --no-default-features
cargo check --lib --target wasm32-unknown-unknown --features game-data,wasm
```

Install the WASM target with your Rust toolchain first. Installed-game and
exact-client capture tests are explicitly ignored; ordinary tests use synthetic
fixtures and numeric golden observations. Historical probe scripts and GPU
integration audits remain in XIV Companion.

## CLI

```sh
cargo run --features game-data --bin icexiv-data -- --game-dir /path/to/game extract \
  chara/base_material/stainingtemplate.stm -o stainingtemplate.stm

cargo run --features game-data --bin icexiv-data -- --game-dir /path/to/game export weapons \
  --generated-at 2026-11-02T00:00:00Z -o weapons.json
```

The install root or its inner `game` directory is accepted. Catalog kinds are
`craft`, `weapons` and `collection`; current sheet mappings target the Chinese
client. Existing destinations are refused unless `--force` is supplied. No
directory tree is created from untrusted internal paths. This is not a hash
reversal tool or an all-assets scanner. Model/VFX preparation is available
through Rust APIs; a general glTF/GLB exporter is not implemented.

## Upstream and local work

Physis is pinned to upstream [`redstrate/Physis`](https://github.com/redstrate/Physis)
commit `3f1f6534644e1cbbb40c8338856f394450b243bd`. There is no Physis fork or
Cargo patch. STM parsing/application, extended MDL geometry, material semantics
and AVFX simulation remain local extensions.

Havok tagfile, skeleton, PAP binding and spline-animation decoding live in
`formats/havok/`, implemented in this repository from the on-disk layout and
standard NURBS / quaternion math. Every read returns an error instead of
panicking, unsupported quantization is rejected at load time, and the spline
knot-window handling is covered by synthetic tests. Real-data verification
compares the decoder with the previous implementation: SKLB rest poses,
`joy.pap` and all 162 `action.pap` animations match bit-for-bit across sampled
frames.

The STM parser preserves per-column/per-stain data and supports the current
Legacy/Dawntrail forms; it is not a lossless writer or a claim of compatibility
with every historical STM encoding. Standard glTF is not treated as a lossless
representation of all FF14 rendering semantics.

## Provenance and licensing

Initial source: `AzurIce/xiv-companion` commit
`1286ba32d1560c09c4f888bd8710e6bc06925ab5`, directory
`crates/xiv-companion-data`, followed by upstream migration and boundary
extraction.

Publication is disabled pending an explicit project license decision. Upstream
Physis is GPL-3.0 and its obligations still apply when distributing linked work.
See [THIRD_PARTY.md](THIRD_PARTY.md) for dependency licensing.
