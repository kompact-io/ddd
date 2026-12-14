{ self }:
{
  config,
  lib,
  pkgs,
  utils,
  ...
}:
let
  cfg = config.services.ddd-server;
  # DynamicUser keeps the state directory here; /var/lib/ddd-server links to it.
  storage = "/var/lib/private/ddd-server";
  mount = "${utils.escapeSystemdPath storage}.mount";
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
      # Storage is a dedicated filesystem: the server stops when it goes away.
      bindsTo = [ mount ];
      after = [ mount ];
      unitConfig.AssertPathIsMountPoint = storage;
      # The environment beats the config file, so the file can't move these.
      environment = {
        DDD_CONFIG = "/etc/ddd-server.toml";
        DDD_LISTEN = "127.0.0.1:3000";
        DDD_DATA = "/var/lib/ddd-server/ddd.redb";
      };
      serviceConfig = {
        ExecStart = "${cfg.package}/bin/ddd-server";
        DynamicUser = true;
        StateDirectory = "ddd-server";
        StateDirectoryMode = "0700";
      };
    };
  };
}
