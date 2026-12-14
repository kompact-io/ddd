{
  pkgs,
  nixpkgs,
  serverModule,
  ddd-server,
  gitRef,
  version,
  configFile ? null,
}:
let
  inherit (pkgs) lib;
  system = nixpkgs.lib.nixosSystem {
    inherit pkgs;
    modules = [
      serverModule
      {
        services.ddd-server = {
          enable = true;
          package = ddd-server;
          inherit configFile;
        };
      }
    ];
  };
  inherit (system) config;
  unit = config.systemd.units."ddd-server.service".unit;
  inherit (config.systemd.services.ddd-server.serviceConfig) User Group;
  sysusers = pkgs.writeText "ddd-sysusers.conf" ''
    g ${Group} -
    u ${User} -:${Group} "DDD server"
  '';
  script = pkgs.writeShellScript "ddd-adhoc" ''
    export PATH=${
      lib.makeBinPath [
        pkgs.coreutils
        pkgs.util-linux
      ]
    }:/run/current-system/sw/bin
    ${builtins.readFile ./deploy.sh}
  '';
in
pkgs.runCommand "ddd-adhoc-deploy"
  {
    nativeBuildInputs = [ (pkgs.python3.withPackages (p: [ p.cbor2 ])) ];
    env = {
      inherit version;
      revision = gitRef;
    };
  }
  ''
    install -Dm644 ${unit}/ddd-server.service "$out/units/ddd-server.service"
    install -Dm644 ${sysusers} "$out/sysusers.d/ddd-server.conf"
    install -Dm755 ${script} "$out/bin/activate"
    install -Dm755 ${script} "$out/bin/deactivate"
    python - "$out/manifest.cbor" "$version" "$revision" <<'PY'
    import sys
    import cbor2

    path, version, revision = sys.argv[1:]
    with open(path, "wb") as manifest:
        cbor2.dump([version, revision], manifest)
    PY
  ''
