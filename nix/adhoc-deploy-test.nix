{
  pkgs,
  adhoc-deploy,
  configuredServer ? null,
}:
let
  inherit (pkgs) lib;
  replacement = adhoc-deploy.overrideAttrs (old: {
    buildCommand = old.buildCommand + "\ntouch \"$out/redeployed\"\n";
  });
  configured = adhoc-deploy.override {
    ddd-server = configuredServer;
    inherit (configuredServer) version;
    gitRef = configuredServer.DDD_GIT_REF;
    configFile = "/etc/ddd-server.toml";
  };
in
pkgs.testers.runNixOSTest {
  name = "ddd-adhoc-deploy";
  requiredFeatures.kvm = false;
  nodes.host = {
    virtualisation = {
      writableStore = true;
      additionalPaths = [
        adhoc-deploy
        replacement
        ./deploy-http-test.py
      ]
      ++ lib.optional (configuredServer != null) configured;
    };
    environment.systemPackages = [
      pkgs.e2fsprogs
      (pkgs.python3.withPackages (p: [ p.cbor2 ]))
    ];
  };
  testScript = ''
    from datetime import timedelta

    initial = "${adhoc-deploy}"
    replacement = "${replacement}"
    mount = "/var/lib/ddd-server"
    image = "/var/tmp/ddd.ext4"
    unit = "ddd-server.service"
    link = f"/run/systemd/system/{unit}"

    def mount_storage():
        disk = host.succeed(f"losetup --find --show {image}").strip()
        host.succeed(f"mount -t ext4 {disk} {mount}")
        return disk

    def smoke(bundle, mode):
        host.wait_for_open_port(3000, addr="127.0.0.1", timeout=timedelta(seconds=30))
        host.succeed(f"python ${./deploy-http-test.py} {bundle}/manifest.cbor {mode}")

    host.start(allow_reboot=True)
    host.wait_for_unit("multi-user.target")

    with subtest("managed unit is not replaced"):
        managed = f"/run/systemd/system.control/{unit}"
        host.succeed(f"mkdir -p /run/systemd/system.control && ln -s /dev/null {managed}")
        host.fail(f"{initial}/bin/activate")
        host.succeed(f"test ! -L {link} && test $(readlink {managed}) = /dev/null")
        host.succeed(f"rm {managed}")

    with subtest("missing or unsuitable filesystem refuses writes"):
        host.succeed(f"mkdir -p {mount}")
        host.fail(f"{initial}/bin/activate")
        host.succeed(f"test ! -e {mount}/db && ! systemctl is-active --quiet {unit}")
        host.succeed(f"mount -t tmpfs tmpfs {mount}")
        host.fail(f"{initial}/bin/activate")
        host.succeed(f"test ! -e {mount}/db && umount {mount}")

    with subtest("activation, restart and replacement"):
        host.succeed(f"truncate -s 48M {image} && mkfs.ext4 -q -F {image}")
        disk = mount_storage()
        host.succeed("echo preserved > /etc/ddd-server.toml")
        host.succeed(f"{initial}/bin/activate")
        host.succeed(f"nix-store --query --roots {initial} | grep -F /run/ddd-adhoc/")
        host.succeed(f"test $(stat -c %U:%G:%a {mount}/db) = ddd-server:ddd-server:700")
        smoke(initial, "seed")
        host.succeed(f"systemctl restart {unit}")
        smoke(initial, "read")
        host.succeed(f"{replacement}/bin/activate")
        host.succeed(f"test ! -L /run/ddd-adhoc/{initial.split('/')[-1]}")
        smoke(replacement, "read")

    with subtest("full disk rejects writes and added capacity restores them"):
        smoke(replacement, "fill")
        host.succeed(f"truncate -s 160M {image} && losetup -c {disk} && resize2fs {disk}")
        host.succeed(f"systemctl restart {unit}")
        smoke(replacement, "recover")

    with subtest("deactivation, mount loss and reboot preserve state"):
        host.succeed(f"{replacement}/bin/deactivate")
        host.succeed(f"test ! -L {link} && test ! -L /run/ddd-adhoc/{replacement.split('/')[-1]}")
        host.succeed(f"! systemctl is-active --quiet {unit} && test -f {mount}/db/ddd.redb")
        host.succeed(f"{replacement}/bin/activate && systemctl stop 'var-lib-ddd\\x2dserver.mount'")
        host.succeed(f"! systemctl is-active --quiet {unit} && ! mountpoint -q {mount}")
        host.succeed(f"mount -t ext4 {disk} {mount} && {replacement}/bin/activate")
        host.reboot()
        host.wait_for_unit("multi-user.target")
        host.succeed(f"test ! -L {link} && test ! -d /run/ddd-adhoc && ! systemctl is-active --quiet {unit}")
        host.succeed("getent passwd ddd-server && grep -x preserved /etc/ddd-server.toml")
        mount_storage()
        host.succeed(f"{replacement}/bin/activate")
        smoke(replacement, "read")
  ''
  + lib.optionalString (configuredServer != null) ''

    with subtest("TOML tunes capabilities without overriding deployment wiring"):
        host.succeed("""cat > /etc/ddd-server.toml <<'TOML'
    listen = "127.0.0.1:3999"
    data = "/var/lib/ddd-server/db/wrong.redb"
    max_blob_size = 4096
    max_blob_lifetime = 7200
    max_ref_lifetime = 3600
    TOML
    """)
        host.succeed("${configured}/bin/activate")
        smoke("${configured}", "configured")
        host.succeed("test ! -e /var/lib/ddd-server/db/wrong.redb")
  '';
}
