# Stop the ad-hoc ddd-server.service; config and state stay.
set -euo pipefail
[[ $EUID == 0 ]] || { echo "ddd-adhoc: run as root" >&2; exit 1; }
unit=ddd-server.service
link=/run/systemd/system/$unit

if [[ $(readlink "$link" || true) == "/run/ddd-adhoc/$unit" ]]; then
    systemctl stop "$unit"
    rm -- "$link"
    systemctl daemon-reload
fi
rm -f /run/ddd-adhoc
