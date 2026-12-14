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
  account = "ddd-server";
  storage = "/var/lib/ddd-server";
  mountUnit = "${utils.escapeSystemdPath storage}.mount";
  prepareStorage = pkgs.writeShellScript "ddd-prepare-storage" ''
    set -eu
    findmnt=${lib.getExe' pkgs.util-linux "findmnt"}
    if [ "$("$findmnt" -nro FSTYPE,FSROOT --mountpoint ${storage})" != 'ext4 /' ] ||
       [ "$("$findmnt" -nro MAJ:MIN --mountpoint ${storage})" = "$("$findmnt" -nro MAJ:MIN --target ${dirOf storage})" ]; then
      echo "DDD requires a dedicated ext4 filesystem mounted at ${storage}" >&2
      exit 1
    fi
    exec ${lib.getExe' pkgs.coreutils "install"} -d -m 0700 -o ${account} -g ${account} ${storage}/db
  '';
in
{
  options.services.ddd-server = {
    enable = lib.mkEnableOption "the DDD server";
    package = lib.mkPackageOption self.packages.${pkgs.stdenv.hostPlatform.system} "ddd-server" { };
    configFile = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "/.*");
      default = null;
      description = "Optional absolute path to the operator's TOML file.";
    };
  };

  config = lib.mkIf cfg.enable {
    users.groups.${account} = { };
    users.users.${account} = {
      isSystemUser = true;
      group = account;
    };

    systemd.services.ddd-server = {
      description = "DDD server";
      wantedBy = [ "multi-user.target" ];
      bindsTo = [ mountUnit ];
      after = [ mountUnit ];
      unitConfig.AssertPathIsMountPoint = storage;
      serviceConfig = {
        User = account;
        Group = account;
        ExecStartPre = "+${prepareStorage}";
        ExecStart = utils.escapeSystemdExecArgs (
          [ "${cfg.package}/bin/ddd-server" ]
          ++ lib.optionals (cfg.configFile != null) [
            "--config"
            cfg.configFile
          ]
          ++ [
            "--listen"
            "127.0.0.1:3000"
            "--data"
            "${storage}/db/ddd.redb"
          ]
        );
        NoNewPrivileges = true;
        ProtectSystem = "strict";
        # This also applies to ExecStartPre, which creates db/.
        ReadWritePaths = storage;
        UMask = "0077";
      };
    };
  };
}
