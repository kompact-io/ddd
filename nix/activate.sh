# Run the bundle's ddd-server.service until deactivation or reboot.
set -euo pipefail
fail() { echo "ddd-adhoc: $*" >&2; exit 1; }

[[ $EUID == 0 ]] || fail "run as root"
[[ -f /etc/ddd-server.toml ]] || fail "missing /etc/ddd-server.toml (it may be empty)"
bundle=$(dirname "$(dirname "$(readlink -f -- "$0")")")
root=/run/ddd-adhoc
unit=ddd-server.service
link=/run/systemd/system/$unit

if [[ $(readlink "$link" || true) != "$root/$unit" ]]; then
    # Not ours: refuse any unit, mask or drop-in the host already has.
    systemctl daemon-reload
    [[ $(systemctl show -P LoadState "$unit") == not-found &&
        -z $(systemctl show -P DropInPaths "$unit") ]] ||
        fail "$unit is already defined on this host"
fi
# The GC root, swapped in one step on redeploy.
nix-store --add-root "$root" --realise "$bundle" >/dev/null
ln -sfT "$root/$unit" "$link"
systemctl daemon-reload
systemctl restart "$unit"
