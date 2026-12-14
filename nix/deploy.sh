# Shared by the two entry points of the NixOS deployment bundle.
set -euo pipefail

fail() { echo "ddd-adhoc: $*" >&2; exit 1; }

[[ $EUID == 0 && $# == 0 ]] || fail "run as root with no arguments"
[[ -e /etc/NIXOS ]] || fail "requires NixOS"
bundle=$(dirname "$(dirname "$(readlink -f -- "$0")")")
state=/run/ddd-adhoc
runtime=/run/systemd/system
unit=ddd-server.service
link=$runtime/$unit

exec 9>/run/lock/ddd-adhoc.lock
flock 9

old=
if [[ -L $link ]]; then
    target=$(readlink "$link")
    if [[ $target =~ ^/run/ddd-adhoc/([a-z0-9]+-ddd-adhoc-deploy)/units/ddd-server\.service$ ]]; then
        old=$state/${BASH_REMATCH[1]}
        [[ $(readlink "$old") == "/nix/store/${old##*/}" && -f $target ]] ||
            fail "not an ad-hoc unit: $link"
    else
        fail "not an ad-hoc unit: $link"
    fi
elif [[ -e $link ]]; then
    fail "not an ad-hoc unit: $link"
fi
if [[ -z $old ]] && systemctl is-active --quiet "$unit"; then
    fail "host unit is already active: $unit"
fi

# Refuse managed units, masks and overrides, including ones not yet loaded
# by PID 1. Do not change or stop an existing host service.
paths=$(systemctl show --property=UnitPath --value)
[[ -n $paths ]] || fail "could not read systemd's unit load paths"
read -ra paths <<< "$paths"
for path in "${paths[@]}"; do
    if [[ $path != "$runtime" && ( -e $path/$unit || -L $path/$unit ) ]]; then
        fail "host unit already exists: $path/$unit"
    fi
    for dropin in "$unit.d" ddd-.service.d; do
        if [[ -e $path/$dropin || -L $path/$dropin ]]; then
            fail "host unit override exists: $path/$dropin"
        fi
    done
done

keep=
case ${0##*/} in
    activate)
        [[ $bundle == /nix/store/*-ddd-adhoc-deploy ]] || fail "run from the Nix store"
        install -d -m 0755 "$state"
        keep=$state/${bundle##*/}
        nix-store --add-root "$keep" --realise "$bundle" >/dev/null
        systemd-sysusers "$keep/sysusers.d/ddd-server.conf"
        if [[ -n $old ]]; then
            [[ $(readlink "$link") == "$target" ]] || fail "runtime unit changed: $link"
            ln -sfnT "$keep/units/$unit" "$link"
        else
            ln -sT "$keep/units/$unit" "$link"
        fi
        systemctl daemon-reload
        systemctl restart "$unit"
        ;;
    deactivate)
        if [[ -n $old ]]; then
            systemctl stop "$unit"
            rm -- "$link"
            systemctl daemon-reload
        fi
        ;;
    *) fail "unknown entry point" ;;
esac

# Includes roots left by a failed activation; never remove the active pin.
for root in "$state/"*-ddd-adhoc-deploy; do
    if [[ $root != "$keep" && -L $root ]]; then
        rm -- "$root"
    fi
done
