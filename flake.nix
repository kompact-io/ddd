{
  description = "DDD: a digital dead drop";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    crane.url = "github:ipetkov/crane";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      crane,
      fenix,
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        inherit (pkgs) lib;

        # Toolchain: fenix stable, plus the two cross targets.
        fenixPkgs = fenix.packages.${system};
        toolchain = fenixPkgs.combine [
          fenixPkgs.stable.cargo
          fenixPkgs.stable.rustc
          fenixPkgs.stable.rust-src
          fenixPkgs.stable.rustfmt
          fenixPkgs.stable.clippy
          fenixPkgs.stable.rust-analyzer
          fenixPkgs.targets.wasm32-unknown-unknown.stable.rust-std
          fenixPkgs.targets.riscv32imc-unknown-none-elf.stable.rust-std
        ];
        craneLib = (crane.mkLib pkgs).overrideToolchain toolchain;

        # Cargo sources, plus the test vectors that ddd-core's and
        # ddd-client's tests include.
        src = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            (craneLib.fileset.commonCargoSources ./.)
            ./vectors/ddd-v1.json
            ./vectors/ddd-v1-patterns.json
          ];
        };

        commonArgs = {
          inherit src;
          # Crates take their version from [workspace.package].
          inherit ((lib.importTOML ./Cargo.toml).workspace.package) version;
          strictDeps = true;
        };

        # Host dependencies for the whole workspace, built once.
        cargoArtifacts = craneLib.buildDepsOnly commonArgs;

        gitRef = self.dirtyRev or self.rev or "unknown";

        # Cross builds: one crate for one target, with its own dependency cache.
        crossArgs =
          {
            crate,
            target,
            extraArgs ? "",
          }:
          commonArgs
          // {
            pname = "${crate}-${target}";
            cargoExtraArgs = "--locked -p ${crate} --target ${target} ${extraArgs}";
            doCheck = false;
          };
        crossBuild =
          args:
          craneLib.cargoBuild (
            crossArgs args
            // {
              cargoArtifacts = craneLib.buildDepsOnly (crossArgs args);
            }
          );

        package =
          name: extraArgs:
          craneLib.buildPackage (
            commonArgs
            // {
              inherit cargoArtifacts;
              pname = name;
              cargoExtraArgs = "--locked -p ${name}";
              doCheck = false; # tests run once, in checks.nextest
            }
            // extraArgs
          );

        ddd-server = package "ddd-server" { DDD_GIT_REF = gitRef; };
        adhoc-deploy = pkgs.callPackage ./nix/adhoc-deploy.nix {
          inherit nixpkgs ddd-server gitRef;
          serverModule = self.nixosModules.ddd-server;
          inherit (commonArgs) version;
        };
        # The `ddd` command-line client.
        ddd-client = package "ddd-client" { DDD_GIT_REF = gitRef; };

        # wasm-bindgen-cli must match the wasm-bindgen crate exactly: take the
        # version from Cargo.lock and pick the matching nixpkgs attribute.
        wasmBindgenVersion =
          (lib.findFirst (p: p.name == "wasm-bindgen") (throw "wasm-bindgen not in Cargo.lock") (
            (lib.importTOML ./Cargo.lock).package
          )).version;
        wasm-bindgen-cli = pkgs."wasm-bindgen-cli_${lib.replaceStrings [ "." ] [ "_" ] wasmBindgenVersion}";

        # ddd-client's `wasm` feature for wasm32, with its own dependency
        # cache. The crate stays an rlib: the cdylib is asked for here.
        wasmArgs =
          crossArgs {
            crate = "ddd-client";
            target = "wasm32-unknown-unknown";
            extraArgs = "--no-default-features --features wasm";
          }
          // {
            pname = "ddd-wasm";
          };
        wasmDeps = craneLib.buildDepsOnly wasmArgs;

        # ddd-wasm as an ES module: ddd.js, ddd_bg.wasm, ddd.d.ts, package.json.
        # `--target web` serves both: Vite loads the .wasm by URL (`await
        # init()`), Node passes its bytes (`initSync({ module })`).
        ddd-wasm =
          let
            packageJson = builtins.toFile "package.json" (
              builtins.toJSON {
                name = "ddd-wasm";
                inherit (commonArgs) version;
                type = "module";
                main = "ddd.js";
                types = "ddd.d.ts";
              }
            );
          in
          craneLib.buildPackage (
            wasmArgs
            // {
              cargoArtifacts = wasmDeps;
              cargoBuildCommand = "cargoWithProfile rustc --lib --crate-type cdylib";
              nativeBuildInputs = [ wasm-bindgen-cli ];
              installPhaseCommand = ''
                wasm-bindgen --target web --out-dir $out --out-name ddd \
                  target/wasm32-unknown-unknown/release/ddd_client.wasm
                cp ${packageJson} $out/package.json
              '';
            }
          );

        # The bindings from Node: chats against an in-memory server.
        ddd-wasm-node = pkgs.runCommand "ddd-wasm-node" { nativeBuildInputs = [ pkgs.nodejs ]; } ''
          DDD_WASM=${ddd-wasm} node --test ${./crates/client/tests/wasm/chat.test.mjs}
          touch $out
        '';

        # The Vue app (app/): `vite build` against ddd-wasm; vitest runs as
        # its check phase. pnpmDeps' hash pins app/pnpm-lock.yaml's packages.
        ddd-app = pkgs.stdenvNoCC.mkDerivation (finalAttrs: {
          pname = "ddd-app";
          inherit (lib.importJSON ./app/package.json) version;
          src = ./app;
          pnpmDeps = pkgs.fetchPnpmDeps {
            inherit (finalAttrs) pname version src;
            fetcherVersion = 5;
            hash = "sha256-J0eQdwFLSPb+E+5Q8Pxr/43WpAuSuxqZZKtMtZ5LvS8=";
          };
          nativeBuildInputs = [
            pkgs.nodejs
            pkgs.pnpm
            pkgs.pnpmConfigHook
          ];
          env = {
            DDD_WASM = ddd-wasm;
            DDD_GIT_REF = gitRef;
          };
          buildPhase = "pnpm build";
          doCheck = true;
          checkPhase = "pnpm test";
          installPhase = "cp -r dist $out";
        });

        # The app's chats (app/src/ddd.test.js) against a real ddd-server on
        # separate free loopback ports for chat and link sharing.
        ddd-app-server = ddd-app.overrideAttrs {
          pname = "ddd-app-server";
          buildPhase = "true";
          checkPhase = ''
            pids=()
            trap 'kill "''${pids[@]}"' EXIT
            for var in DDD_SERVER DDD_SHARE_SERVER; do
              port=$(node -e 'const s = require("net").createServer().listen(0, "127.0.0.1", () => { console.log(s.address().port); s.close(); })')
              ${ddd-server}/bin/ddd-server --listen 127.0.0.1:$port --data "$TMPDIR/$var.redb" &
              pids+=($!)
              url=http://127.0.0.1:$port
              export "$var=$url"
              for i in $(seq 100); do
                node -e 'fetch(process.argv[1] + "/ddd/v1/").catch(() => process.exit(1))' "$url" && break
                sleep 0.1
              done
            done
            pnpm vitest run src/ddd.test.js
          '';
          installPhase = "touch $out";
        };

        # The crates documented.
        docs = craneLib.cargoDoc (
          commonArgs
          // {
            inherit cargoArtifacts;
            cargoDocExtraArgs = "--workspace --no-deps";
          }
        );

        site = pkgs.runCommand "ddd-site" { nativeBuildInputs = [ pkgs.pandoc ]; } ''
          mkdir -p $out
          cp -r ${docs}/share/doc $out/doc
          chmod -R u+w $out/doc
          # The spec, docs/*.md, as HTML, links between them kept.
          mkdir $out/docs
          for f in ${./docs}/*.md; do
            pandoc --standalone --toc --shift-heading-level-by=-1 \
              -o $out/docs/$(basename $f .md).html $f
          done
          sed -i -E 's/\.md(#[^"]*)?"/.html\1"/g' $out/docs/*.html
          cp ${./site/index.html} $out/index.html
          cp -r ${ddd-app} $out/app
        '';
      in
      {
        packages = {
          inherit
            ddd-server
            ddd-client
            ddd-wasm
            ddd-app
            site
            ;
          default = ddd-server;
        }
        // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
          inherit adhoc-deploy;
          adhoc-deploy-test = pkgs.callPackage ./nix/adhoc-deploy-test.nix { inherit adhoc-deploy; };
        };

        checks = {
          inherit ddd-server ddd-client site;

          ddd-server-version = pkgs.runCommand "ddd-server-version" { } ''
            actual=$(${ddd-server}/bin/ddd-server --version)
            expected=${lib.escapeShellArg "ddd-server ${commonArgs.version} (${gitRef})"}
            if [ "$actual" != "$expected" ]; then
              echo "Expected: $expected"
              echo "Actual:   $actual"
              exit 1
            fi
            touch $out
          '';

          clippy = craneLib.cargoClippy (
            commonArgs
            // {
              inherit cargoArtifacts;
              cargoClippyExtraArgs = "--workspace --all-targets -- -D warnings";
            }
          );

          fmt = craneLib.cargoFmt { inherit src; };

          nextest = craneLib.cargoNextest (
            commonArgs
            // {
              inherit cargoArtifacts;
              cargoNextestExtraArgs = "--workspace";
              # ddd-e2e builds the client's HTTP transport, which loads the
              # system's CA certificates (none in the sandbox) even for http.
              SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
            }
          );

          # Proves ddd-core is no_std: this target has no std library.
          ddd-core-riscv32 = crossBuild {
            crate = "ddd-core";
            target = "riscv32imc-unknown-none-elf";
          };

          # ddd-dto is no_std too without its `std` feature.
          ddd-dto-riscv32 = crossBuild {
            crate = "ddd-dto";
            target = "riscv32imc-unknown-none-elf";
            extraArgs = "--no-default-features";
          };

          # ddd-client's protocol client and patterns are no_std too
          # without `std` and `cli` (`chat` and `feed` bring in every pattern).
          ddd-client-riscv32 = crossBuild {
            crate = "ddd-client";
            target = "riscv32imc-unknown-none-elf";
            extraArgs = "--no-default-features --features chat,feed";
          };

          # ddd-client's features form a strict hierarchy: build and test it
          # with each alone, so code of one that reaches up to a feature it
          # doesn't enable fails to compile.
          ddd-client-features = craneLib.mkCargoDerivation (
            commonArgs
            // {
              inherit cargoArtifacts;
              pname = "ddd-client-features";
              doInstallCargoArtifacts = false;
              buildPhaseCargoCommand = ''
                for f in "" std capability pointer feed identity read-sharing chat cli wasm; do
                  cargo test --locked -p ddd-client --no-default-features --features "$f"
                done
              '';
              installPhaseCommand = "touch $out";
            }
          );

          # Builds ddd-wasm for wasm32-unknown-unknown, then tests it in Node.
          inherit ddd-wasm ddd-wasm-node;

          # The `wasm` module is for wasm32: lint it there.
          ddd-wasm-clippy = craneLib.cargoClippy (
            wasmArgs
            // {
              cargoArtifacts = wasmDeps;
              cargoClippyExtraArgs = "--lib -- -D warnings";
            }
          );

          # Builds the app and runs its tests (vitest, against a mock server).
          inherit ddd-app;
        }
        # The app against a real server: loopback networking in the sandbox.
        // lib.optionalAttrs pkgs.stdenv.isLinux { inherit ddd-app-server adhoc-deploy; };

        devShells.default = craneLib.devShell {
          packages = [
            wasm-bindgen-cli
            pkgs.cargo-nextest
            pkgs.nodejs
            pkgs.pnpm
          ];
        };

        formatter = pkgs.nixfmt;
      }
    )
    // {
      nixosModules.ddd-server = import ./nix/server.nix { inherit self; };
    };
}
