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
  manifest = pkgs.writeText "ddd-manifest.json" (
    builtins.toJSON {
      inherit version;
      revision = gitRef;
    }
  );
in
pkgs.runCommand "ddd-adhoc-deploy" { } ''
  install -Dm644 ${unit}/ddd-server.service "$out/units/ddd-server.service"
  install -Dm644 ${sysusers} "$out/sysusers.d/ddd-server.conf"
  install -Dm644 ${manifest} "$out/manifest.json"
  install -Dm755 ${script} "$out/bin/activate"
  install -Dm755 ${script} "$out/bin/deactivate"
''
