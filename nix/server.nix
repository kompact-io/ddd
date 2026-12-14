{ self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.ddd-server;
in
{
  options.services.ddd-server = {
    enable = lib.mkEnableOption "the DDD server";
    package = lib.mkPackageOption self.packages.${pkgs.stdenv.hostPlatform.system} "ddd-server" { };
  };

  config = lib.mkIf cfg.enable {
    systemd.services.ddd-server = {
      description = "DDD server";
      wantedBy = [ "multi-user.target" ];
      # The environment beats the config file, so the file can't move the data.
      environment = {
        DDD_CONFIG = "/etc/ddd-server.toml";
        DDD_DATA = "/var/lib/ddd-server/ddd.redb";
      };
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/ddd-server";
        # systemd makes the user and the state directory.
        DynamicUser = true;
        StateDirectory = "ddd-server";
      };
    };
  };
}
