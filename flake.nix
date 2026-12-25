{
  description = "IceXIV native and WebGPU equipment renderer";

  inputs = {
    notist.url = "github:AzurIce/notist";
    notist-components = {
      url = "github:AzurIce/notist-components";
      flake = false;
    };
    nixpkgs.follows = "notist/nixpkgs";
    crane.follows = "notist/crane";
    rust-overlay.follows = "notist/rust-overlay";
    flake-utils.follows = "notist/flake-utils";
  };

  outputs =
    {
      nixpkgs,
      crane,
      rust-overlay,
      flake-utils,
      notist,
      notist-components,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };
        rust = pkgs.rust-bin.stable.latest.default.override {
          targets = [ "wasm32-unknown-unknown" ];
          extensions = [
            "rust-src"
            "rust-analyzer"
          ];
        };
        craneLib = (crane.mkLib pkgs).overrideToolchain rust;
        cli = pkgs.buildWasmBindgenCli rec {
          src = pkgs.fetchCrate {
            pname = "wasm-bindgen-cli";
            version = "0.2.129";
            hash = "sha256-pcecKQd7E8Opw6bkFoE569epUi7gh5qpQF1e5PJY6V8=";
          };
          cargoDeps = pkgs.rustPlatform.fetchCargoVendor {
            inherit src;
            inherit (src) pname version;
            hash = "sha256-vmUrWVU7kPJJxO5qIVeAkwQyWDELO1Z4Z5gitz2kco8=";
          };
        };
        source =
          paths:
          pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions paths;
          };
        desktopLibraryPath = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux (
          pkgs.lib.makeLibraryPath (with pkgs; [
            vulkan-loader
            wayland
            libxkbcommon
            libx11
            libxcursor
            libxi
            libxrandr
          ])
        );
        common = {
          pname = "icexiv-renderer";
          version = (fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = source [
            ./Cargo.toml
            ./Cargo.lock
            ./api-inventory.txt
            ./build.rs
            ./shaders
            ./crates
            ./src
            ./examples
            ./tests
            ./docs/verification/anim-tmb-parity/census.json
            ./web
            ./package.json
            ./README.md
          ];
          strictDeps = true;
          CARGO_BUILD_JOBS = "4";
          cargoExtraArgs = "--locked --lib";
        };
        build =
          args:
          craneLib.mkCargoDerivation (
            common
            // args
            // {
              cargoArtifacts = craneLib.buildDepsOnly (
                common
                // pkgs.lib.optionalAttrs (args ? CARGO_BUILD_TARGET) {
                  inherit (args) CARGO_BUILD_TARGET;
                }
                // pkgs.lib.optionalAttrs (args ? CARGO_PROFILE) {
                  inherit (args) CARGO_PROFILE;
                }
              );
              buildPhaseCargoCommand =
                args.buildPhaseCargoCommand or "cargo build --locked --release --lib -j4";
              doCheck = false;
            }
          );
        native = build {
          installPhaseCommand = "install -Dm644 target/release/libicexiv_renderer.rlib $out/lib/libicexiv_renderer.rlib";
        };
        inspector = craneLib.buildPackage (common // {
          pname = "icexiv-inspector";
          cargoExtraArgs = "--locked --features inspector";
          # Crane's dependency-only source omits implicit integration-test
          # targets. Select public_api when testing the actual source below.
          cargoArtifacts = craneLib.buildDepsOnly (common // {
            pname = "icexiv-inspector";
            cargoExtraArgs = "--locked --features inspector";
            doCheck = false;
          });
          cargoBuildExtraArgs = "--bin icexiv-inspector";
          cargoTestExtraArgs = "--lib --test public_api -- --test-threads=4";
          nativeBuildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.makeWrapper ];
          postInstall = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
            wrapProgram "$out/bin/icexiv-inspector" --prefix LD_LIBRARY_PATH : "${desktopLibraryPath}"
          '';
          meta.mainProgram = "icexiv-inspector";
        });
        action-import = craneLib.buildPackage {
          pname = "icexiv-action";
          version = common.version;
          src = source [
            ./tools/action/Cargo.toml
            ./tools/action/Cargo.lock
            ./tools/action/import_action.rs
            ./tools/action/visual_commands.rs
            ./tools/action/pack_action.rs
            ./tools/action/data_snapshot
            ./src/assets/formats/tmb.rs
            ./tests/fixtures/tmb
          ];
          cargoLock = ./tools/action/Cargo.lock;
          postUnpack = ''sourceRoot="$sourceRoot/tools/action"'';
          CARGO_BUILD_JOBS = "3";
          doCheck = false;
        };
        sdk = build {
          CARGO_BUILD_TARGET = "wasm32-unknown-unknown";
          CARGO_PROFILE = "wasm-release";
          buildPhaseCargoCommand = "cargo build --locked --profile wasm-release --lib -j4";
          nativeBuildInputs = [
            cli
            pkgs.binaryen
          ];
          installPhaseCommand = ''
            mkdir -p $out
            wasm-bindgen --target web --out-dir $out/pkg target/wasm32-unknown-unknown/wasm-release/icexiv_renderer.wasm
            wasm-opt -O1 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-multivalue --enable-reference-types -o $out/pkg/icexiv_renderer_bg.wasm $out/pkg/icexiv_renderer_bg.wasm
            cp package.json README.md $out/
            cp web/icexiv-viewport.js web/icexiv-viewport.d.ts web/scene-protocol.d.ts web/scene-recipes.js web/icexiv-controls.js web/icexiv-timeline.js web/effect-worker.js $out/pkg/
          '';
        };
        siteConfig = fromTOML (builtins.readFile ./Notist.toml);
        peleSource =
          pkgs.lib.findFirst (dep: dep.url == siteConfig.dependencies.pele.git) null
            (fromTOML (builtins.readFile ./Notist.lock)).git;
        site =
          assert peleSource.rev == notist-components.rev;
          pkgs.runCommand "icexiv-renderer-docs"
            { nativeBuildInputs = [ notist.packages.${system}.default ]; }
            ''
              cp -r ${
                source (
                  [
                    ./Notist.toml
                    ./Notist.lock
                    ./docs
                  ]
                  ++ map (mount: ./. + "/${mount.source}") siteConfig.site.mounts
                )
              }/. .
              # Keep Notist's Git package identity so component URLs match local builds.
              export XDG_CACHE_HOME="$TMPDIR/cache"
              checkout="$XDG_CACHE_HOME/notist/git/${builtins.hashString "sha256" peleSource.url}/checkouts/${peleSource.rev}"
              mkdir -p "$checkout"
              cp -r ${notist-components}/. "$checkout/"
              printf '%s\n' 'version = 1' 'url = "${peleSource.url}"' 'sha = "${peleSource.rev}"' > "$checkout.meta.toml"
              notist ssg build --offline
              cp -r notist-output/icexiv-renderer $out
            '';
      in
      {
        packages = {
          default = native;
          inherit native inspector sdk site action-import;
        };
        checks = { inherit native inspector sdk site action-import; };
        formatter = pkgs.nixfmt;
        devShells.default = craneLib.devShell {
          packages = [
            cli
            pkgs.binaryen
            pkgs.just
            pkgs.miniserve
            pkgs.nodejs
            pkgs.nixfmt
            notist.packages.${system}.default
          ];
          LD_LIBRARY_PATH = desktopLibraryPath;
        };
      }
    );
}
