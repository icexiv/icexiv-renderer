# Renderer development tasks. Run `nix develop` first.
# Build the SDK without npm: cargo + wasm-bindgen + static JS copies.
build:
	cargo build --locked --release -j4 --target wasm32-unknown-unknown
	wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/icexiv_renderer.wasm
	cp web/component.js web/component.d.ts web/icexiv-viewport.js web/icexiv-viewport.d.ts web/scene-graph.js web/icexiv-controls.js web/icexiv-timeline.js pkg/
	cargo build --locked --lib -j4 --release --target wasm32-unknown-unknown --manifest-path effects/Cargo.toml
	wasm-bindgen --target web --out-dir pkg/effects effects/target/wasm32-unknown-unknown/release/icexiv_effects.wasm
	cp web/effect-worker.js pkg/effects/

# Rebuild only the resident-effect WASM and its worker source.
build-effects:
	cargo build --locked --lib -j4 --release --target wasm32-unknown-unknown --manifest-path effects/Cargo.toml
	wasm-bindgen --target web --out-dir pkg/effects effects/target/wasm32-unknown-unknown/release/icexiv_effects.wasm
	cp web/effect-worker.js pkg/effects/

# Generate web/lab/index.json without serving it.
lab-index: _check
	python3 tools/render_lab.py

# Generate only items with resident effects (smaller index).
lab-effects-index: _check
	python3 tools/render_lab.py --effects-only

# Pass a starting port as `just lab 9000`; the next free port is used.
# Generate the full index and serve a minimal staging root with miniserve.
lab port="8765": _check
	#!/usr/bin/env bash
	set -euo pipefail
	command -v miniserve >/dev/null || { echo "miniserve not found; run inside nix develop" >&2; exit 1; }
	port="{{port}}"
	while ! python3 -c 'import socket,sys; s=socket.socket(); s.bind(("127.0.0.1", int(sys.argv[1]))); s.close()' "$port" 2>/dev/null; do
	  port=$((port + 1))
	done
	db="${ICEXIV_DB:-../icexiv-db}"
	python3 tools/render_lab.py --db "$db" --data-root ../../../icexiv-db/game-assets/models/
	root="$(mktemp -d "${TMPDIR:-/tmp}/icexiv-render-lab.XXXXXX")"
	trap 'rm -rf "$root"' EXIT INT TERM
	mkdir -p "$root/icexiv-renderer/web" "$root/icexiv-db/game-assets"
	ln -s "$PWD/pkg" "$root/icexiv-renderer/pkg"
	ln -s "$PWD/web/lab" "$root/icexiv-renderer/web/lab"
	ln -s "$(cd "$db" && pwd)/game-assets/models" "$root/icexiv-db/game-assets/models"
	printf '<meta http-equiv="refresh" content="0;url=/icexiv-renderer/web/lab/">' > "$root/index.html"
	echo "Render lab: http://127.0.0.1:${port}/icexiv-renderer/web/lab/"
	miniserve "$root" --index index.html -i 127.0.0.1 -p "$port"

# Same as `lab`, but index and list only items with resident effects.
lab-effects port="8765": _check
	#!/usr/bin/env bash
	set -euo pipefail
	command -v miniserve >/dev/null || { echo "miniserve not found; run inside nix develop" >&2; exit 1; }
	port="{{port}}"
	while ! python3 -c 'import socket,sys; s=socket.socket(); s.bind(("127.0.0.1", int(sys.argv[1]))); s.close()' "$port" 2>/dev/null; do
	  port=$((port + 1))
	done
	db="${ICEXIV_DB:-../icexiv-db}"
	python3 tools/render_lab.py --db "$db" --data-root ../../../icexiv-db/game-assets/models/ --effects-only
	root="$(mktemp -d "${TMPDIR:-/tmp}/icexiv-render-lab.XXXXXX")"
	trap 'rm -rf "$root"' EXIT INT TERM
	mkdir -p "$root/icexiv-renderer/web" "$root/icexiv-db/game-assets"
	ln -s "$PWD/pkg" "$root/icexiv-renderer/pkg"
	ln -s "$PWD/web/lab" "$root/icexiv-renderer/web/lab"
	ln -s "$(cd "$db" && pwd)/game-assets/models" "$root/icexiv-db/game-assets/models"
	printf '<meta http-equiv="refresh" content="0;url=/icexiv-renderer/web/lab/">' > "$root/index.html"
	echo "Render lab: http://127.0.0.1:${port}/icexiv-renderer/web/lab/"
	miniserve "$root" --index index.html -i 127.0.0.1 -p "$port"

_check:
	@test -f pkg/component.js || (echo "missing pkg/component.js; run `just build` first" >&2; exit 1)
