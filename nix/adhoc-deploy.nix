# The ddd-server unit from the NixOS module, with scripts to run it ad hoc.
{
  pkgs,
  nixpkgs,
  serverModule,
  ddd-server,
}:
let
  system = nixpkgs.lib.nixosSystem {
    inherit pkgs;
    modules = [
      serverModule
      {
        services.ddd-server = {
          enable = true;
          package = ddd-server;
        };
      }
    ];
  };
  unit = system.config.systemd.units."ddd-server.service".unit;
  script = name: pkgs.writeShellScript name (builtins.readFile ./${name}.sh);
in
pkgs.runCommand "ddd-adhoc-deploy" { } ''
  install -Dm644 ${unit}/ddd-server.service $out/ddd-server.service
  install -Dm755 ${script "activate"} $out/bin/activate
  install -Dm755 ${script "deactivate"} $out/bin/deactivate
''
