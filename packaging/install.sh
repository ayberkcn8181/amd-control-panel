#!/usr/bin/env bash
# Builds and installs amdcp (GUI + daemon) on distributions without an amdcp
# package: Gentoo, Void, Artix, Alpine, Slackware, ... Works with systemd,
# OpenRC and runit.
#
#   sudo ./packaging/install.sh                 install GUI and daemon to /usr/local
#   sudo ./packaging/install.sh --no-gui        daemon only
#   sudo ./packaging/install.sh --no-password   wheel members apply settings without a prompt
#   sudo ./packaging/install.sh --uninstall
#
# Packagers: DESTDIR=/tmp/stage PREFIX=/usr ./packaging/install.sh --no-build
# stages files without root, without touching services (build first with
# `make`-style steps, see README). INIT=systemd|openrc|runit|none overrides
# init-system detection.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PREFIX=${PREFIX:-/usr/local}
DESTDIR=${DESTDIR:-}
GUI=1 BUILD=1 NOPASS=0 UNINSTALL=0

for arg in "$@"; do
    case $arg in
        --no-gui) GUI=0 ;;
        --no-build) BUILD=0 ;;
        --no-password) NOPASS=1 ;;
        --uninstall) UNINSTALL=1 ;;
        -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

if [[ -z $DESTDIR ]]; then
    [[ $EUID -eq 0 ]] || { echo "run with sudo (or set DESTDIR to stage files)" >&2; exit 1; }
    if [[ -e /etc/NIXOS ]]; then
        echo "NixOS is configured declaratively; see the NixOS section of README.md" >&2; exit 1
    fi
    for check in "rpm -q amdcp" "dpkg -s amdcp" "pacman -Q amdcp" "xbps-query amdcp"; do
        if command -v "${check%% *}" >/dev/null && $check >/dev/null 2>&1; then
            echo "the amdcp package is installed and already ships these files" >&2; exit 1
        fi
    done
fi

detect_init() {
    if [[ -n ${INIT:-} ]]; then echo "$INIT"
    elif [[ -d /run/systemd/system ]]; then echo systemd
    elif command -v openrc-run >/dev/null || [[ -x /sbin/openrc-run ]]; then echo openrc
    elif command -v sv >/dev/null && [[ -d /etc/sv || -d /etc/runit/sv ]]; then echo runit
    else echo none
    fi
}
INIT_SYSTEM=$(detect_init)

BINDIR=$PREFIX/bin
DATADIR=$PREFIX/share
# D-Bus and polkit only read these locations, whatever the prefix.
if [[ $PREFIX == /usr ]]; then
    DBUS_DIR=/usr/share/dbus-1/system.d
    SYSTEMD_DIR=/usr/lib/systemd/system
else
    DBUS_DIR=/etc/dbus-1/system.d
    SYSTEMD_DIR=/etc/systemd/system
fi
POLKIT_ACTIONS=/usr/share/polkit-1/actions
POLKIT_RULES=/etc/polkit-1/rules.d
RUNIT_DIR=/etc/sv
# elogind runs these after resume; the hook restarts the daemon to re-apply settings.
ELOGIND_SLEEP_DIR=""
for d in /usr/lib/elogind/system-sleep /lib64/elogind/system-sleep /lib/elogind/system-sleep; do
    if [[ -d $d ]]; then ELOGIND_SLEEP_DIR=$d; break; fi
done
[[ -n $ELOGIND_SLEEP_DIR ]] || ELOGIND_SLEEP_DIR=/usr/lib/elogind/system-sleep
if [[ -d /etc/runit/sv && ! -d /etc/sv ]]; then RUNIT_DIR=/etc/runit/sv; fi   # Artix

FILES=(
    "$BINDIR/amdcp-daemon" "$BINDIR/amdcp"
    "$DBUS_DIR/io.github.amdcp.Daemon.conf" "$POLKIT_ACTIONS/io.github.amdcp.policy"
    "$POLKIT_RULES/49-amdcp-wheel.rules"
    "$SYSTEMD_DIR/amdcp-daemon.service" "$SYSTEMD_DIR/amdcp-resume.service"
    /etc/init.d/amdcp-daemon
    "$ELOGIND_SLEEP_DIR/amdcp"
    "$DATADIR/applications/amdcp.desktop"
    "$DATADIR/icons/hicolor/32x32/apps/amdcp.png" "$DATADIR/icons/hicolor/128x128/apps/amdcp.png"
    "$DATADIR/icons/hicolor/256x256/apps/amdcp.png" "$DATADIR/icons/hicolor/scalable/apps/amdcp.svg"
    "$DATADIR/doc/amdcp/README.md"
)

reload_dbus() {
    # Works with dbus-daemon and dbus-broker, with or without systemd.
    dbus-send --system --type=method_call --dest=org.freedesktop.DBus / org.freedesktop.DBus.ReloadConfig 2>/dev/null || true
}

runit_service_dir() {
    for d in /var/service /run/runit/service /etc/runit/runsvdir/default; do
        if [[ -d $d ]]; then echo "$d"; return 0; fi
    done
    return 0
}

if (( UNINSTALL )); then
    if [[ -z $DESTDIR ]]; then
        case $INIT_SYSTEM in
            systemd) systemctl disable --now amdcp-daemon.service amdcp-resume.service 2>/dev/null || true ;;
            openrc) rc-service amdcp-daemon stop 2>/dev/null || true; rc-update del amdcp-daemon default 2>/dev/null || true ;;
            runit)
                svdir=$(runit_service_dir)
                if [[ -n $svdir ]]; then rm -f "$svdir/amdcp-daemon"; fi ;;
        esac
    fi
    for f in "${FILES[@]}"; do rm -f "$DESTDIR$f"; done
    rm -rf "$DESTDIR$RUNIT_DIR/amdcp-daemon" "$DESTDIR$DATADIR/doc/amdcp"
    if [[ -z $DESTDIR ]]; then
        if [[ $INIT_SYSTEM == systemd ]]; then systemctl daemon-reload; fi
        reload_dbus
    fi
    echo "removed (settings kept in /etc/amdcp)"
    exit 0
fi

if (( BUILD )); then
    # Build as the invoking user so target/ and node_modules/ stay theirs.
    as_user() { if [[ -n ${SUDO_USER:-} ]]; then sudo -u "$SUDO_USER" bash -lc "$1"; else bash -lc "$1"; fi; }
    as_user "cd '$ROOT' && cargo build --release --locked -p amdcp-daemon"
    if (( GUI )); then
        as_user "cd '$ROOT/app' && npm ci --no-fund --no-audit && npm run build"
        # custom-protocol embeds the built frontend instead of loading the dev server.
        as_user "cd '$ROOT' && cargo build --release --locked -p amdcp-app --features tauri/custom-protocol"
    fi
fi

inst() { install -D -m "$1" "$2" "$DESTDIR$3"; }
subst() { sed -e "s|@BINDIR@|$BINDIR|g" -e "s|/usr/bin/amdcp-daemon|$BINDIR/amdcp-daemon|g" "$1"; }

inst 755 "$ROOT/target/release/amdcp-daemon" "$BINDIR/amdcp-daemon"
inst 644 "$ROOT/packaging/dbus/io.github.amdcp.Daemon.conf" "$DBUS_DIR/io.github.amdcp.Daemon.conf"
inst 644 "$ROOT/packaging/polkit/io.github.amdcp.policy" "$POLKIT_ACTIONS/io.github.amdcp.policy"
if (( NOPASS )); then inst 644 "$ROOT/packaging/polkit/49-amdcp-wheel.rules" "$POLKIT_RULES/49-amdcp-wheel.rules"; fi
inst 644 "$ROOT/README.md" "$DATADIR/doc/amdcp/README.md"
inst 644 "$ROOT/packaging/polkit/49-amdcp-wheel.rules" "$DATADIR/doc/amdcp/49-amdcp-wheel.rules.example"

case $INIT_SYSTEM in
    systemd)
        mkdir -p "$DESTDIR$SYSTEMD_DIR"
        subst "$ROOT/packaging/systemd/amdcp-daemon.service" > "$DESTDIR$SYSTEMD_DIR/amdcp-daemon.service"
        inst 644 "$ROOT/packaging/systemd/amdcp-resume.service" "$SYSTEMD_DIR/amdcp-resume.service"
        chmod 644 "$DESTDIR$SYSTEMD_DIR/amdcp-daemon.service" ;;
    openrc)
        mkdir -p "$DESTDIR/etc/init.d"
        subst "$ROOT/packaging/openrc/amdcp-daemon" > "$DESTDIR/etc/init.d/amdcp-daemon"
        chmod 755 "$DESTDIR/etc/init.d/amdcp-daemon" ;;
    runit)
        mkdir -p "$DESTDIR$RUNIT_DIR/amdcp-daemon/log"
        subst "$ROOT/packaging/runit/amdcp-daemon/run" > "$DESTDIR$RUNIT_DIR/amdcp-daemon/run"
        inst 755 "$ROOT/packaging/runit/amdcp-daemon/log/run" "$RUNIT_DIR/amdcp-daemon/log/run"
        chmod 755 "$DESTDIR$RUNIT_DIR/amdcp-daemon/run" ;;
    none) echo "warning: no supported init system found; start $BINDIR/amdcp-daemon as root yourself" >&2 ;;
esac
if [[ $INIT_SYSTEM == openrc || $INIT_SYSTEM == runit ]]; then
    inst 755 "$ROOT/packaging/elogind/amdcp" "$ELOGIND_SLEEP_DIR/amdcp"
fi

if (( GUI )); then
    inst 755 "$ROOT/target/release/amdcp-app" "$BINDIR/amdcp"
    icons=$ROOT/app/src-tauri/icons
    inst 644 "$icons/32x32.png" "$DATADIR/icons/hicolor/32x32/apps/amdcp.png"
    inst 644 "$icons/128x128.png" "$DATADIR/icons/hicolor/128x128/apps/amdcp.png"
    inst 644 "$icons/128x128@2x.png" "$DATADIR/icons/hicolor/256x256/apps/amdcp.png"
    inst 644 "$icons/icon.svg" "$DATADIR/icons/hicolor/scalable/apps/amdcp.svg"
    mkdir -p "$DESTDIR$DATADIR/applications"
    sed -e "s|{{exec}}|amdcp|g" -e "s|{{icon}}|amdcp|g" -e "s|{{categories}}|System;Settings;HardwareSettings;|g" \
        "$ROOT/packaging/linux/amdcp.desktop" > "$DESTDIR$DATADIR/applications/amdcp.desktop"
    chmod 644 "$DESTDIR$DATADIR/applications/amdcp.desktop"
fi

if [[ -n $DESTDIR ]]; then
    echo "staged into $DESTDIR (init: $INIT_SYSTEM); services were not touched"
    exit 0
fi

command -v restorecon >/dev/null && restorecon -R "$BINDIR/amdcp-daemon" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q "$DATADIR/icons/hicolor" 2>/dev/null || true
reload_dbus

case $INIT_SYSTEM in
    systemd)
        systemctl daemon-reload
        systemctl enable amdcp-resume.service amdcp-daemon.service
        systemctl restart amdcp-daemon.service
        systemctl --no-pager --lines=5 status amdcp-daemon.service || true ;;
    openrc)
        rc-update add amdcp-daemon default
        rc-service amdcp-daemon restart ;;
    runit)
        svdir=$(runit_service_dir)
        if [[ -n $svdir ]]; then
            ln -sfn "$RUNIT_DIR/amdcp-daemon" "$svdir/amdcp-daemon"
            sleep 6 # runsvdir scans every 5 s
            sv status amdcp-daemon || true
        else
            echo "link $RUNIT_DIR/amdcp-daemon into your runsvdir to start the daemon" >&2
        fi ;;
esac
echo "installed (init: $INIT_SYSTEM). Start the GUI with: amdcp"
