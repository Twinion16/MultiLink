#!/bin/sh
# Puts multilink-server and its systemd units on this Linux machine.
#
# Prints what it does and asks first. It never replaces settings or keys, and
# never starts the server. "rollback" returns to the previous program.
set -eu

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$HERE/../.."
PROGRAM="/usr/local/bin/multilink-server"
PREVIOUS="/usr/local/lib/multilink/multilink-server.previous"
SCRIPT="/usr/local/lib/multilink/server-network.sh"
UNITS="/etc/systemd/system"
CONFIG="/etc/multilink"

usage() {
    cat <<'USAGE'
Usage: install.sh install PROGRAM [--yes]
       install.sh rollback [--yes]
       install.sh uninstall [--yes]

  install     install or update; PROGRAM is the multilink-server file
  rollback    go back to the program from before the last update
  uninstall   stop and remove everything except /etc/multilink
  --yes       do not ask
USAGE
}

fail() {
    echo "error: $1" >&2
    exit 1
}

confirm() {
    [ "$ASSUME_YES" = 1 ] && return 0
    printf 'Continue? Type "yes": '
    read -r answer || answer=""
    [ "$answer" = "yes" ] || fail "nothing was changed"
}

is_active() {
    systemctl is-active --quiet multilink-server
}

# The new program has to accept the settings before it replaces a running one.
check_program() {
    [ -f "$1" ] && [ -x "$1" ] || fail "$1 is not a program"
    "$1" --version || fail "$1 does not run on this machine"
    if is_active; then
        "$1" check "$CONFIG/server.toml" || fail "$1 does not accept the settings"
    fi
}

restart_if_active() {
    is_active || return 0
    systemctl restart multilink-network multilink-server || true
    sleep 2
    is_active || fail "the server does not run; see: journalctl -u multilink-server"
    echo "the server was restarted"
}

create_settings() {
    if ! id multilink >/dev/null 2>&1; then
        useradd --system --user-group --no-create-home --home-dir /nonexistent \
            --shell /usr/sbin/nologin multilink
    fi
    install -d -o root -g multilink -m 0750 "$CONFIG"
    if [ ! -e "$CONFIG/server.toml" ]; then
        # The server may write only to its folder in /run.
        sed 's|^status_file = .*|status_file = "/run/multilink/status.json"|' \
            "$REPO/crates/multilink-server/server.example.toml" > "$CONFIG/server.toml"
    fi
    [ -e "$CONFIG/network.env" ] || cp "$HERE/network.env" "$CONFIG/network.env"
    [ -e "$CONFIG/server.key" ] || "$PROGRAM" new-key "$CONFIG/server.key" > "$CONFIG/server.pub"
    [ -e "$CONFIG/psk.key" ] || "$PROGRAM" new-psk "$CONFIG/psk.key"
    chown multilink:multilink "$CONFIG/server.key" "$CONFIG/psk.key"
    chmod 0600 "$CONFIG/server.key" "$CONFIG/psk.key"
}

[ $# -ge 1 ] || { usage; exit 2; }
ACTION="$1"
shift
NEW=""
if [ "$ACTION" = install ]; then
    [ $# -ge 1 ] || { usage; exit 2; }
    NEW="$1"
    shift
fi
ASSUME_YES=0
for option in "$@"; do
    [ "$option" = --yes ] || { usage; exit 2; }
    ASSUME_YES=1
done
[ "$(id -u)" = 0 ] || fail "run this with sudo"

case "$ACTION" in
    install)
        check_program "$NEW"
        echo "This installs $PROGRAM, two systemd units and,"
        echo "if they are missing, the user multilink and the files in $CONFIG."
        ! is_active || echo "The running server is restarted. Connections pause for some seconds."
        confirm
        umask 022
        install -d -m 0755 "$(dirname "$SCRIPT")"
        install -m 0755 "$NEW" "$PROGRAM.new"
        if [ -e "$PROGRAM" ] && ! cmp -s "$PROGRAM" "$PROGRAM.new"; then
            cp -p "$PROGRAM" "$PREVIOUS"
        fi
        mv "$PROGRAM.new" "$PROGRAM"
        install -m 0755 "$REPO/scripts/linux/server-network.sh" "$SCRIPT"
        for unit in multilink-network.service multilink-server.service; do
            install -m 0644 "$HERE/$unit" "$UNITS/$unit"
        done
        create_settings
        systemctl daemon-reload
        restart_if_active
        [ ! -e "$CONFIG/server.pub" ] || echo "public key of this server: $(cat "$CONFIG/server.pub")"
        echo "installed: $(sha256sum "$PROGRAM")"
        ;;
    rollback)
        [ -e "$PREVIOUS" ] || fail "there is no previous program"
        check_program "$PREVIOUS"
        echo "This swaps the current and the previous $PROGRAM."
        confirm
        cp -p "$PROGRAM" "$PREVIOUS.new"
        cp -p "$PREVIOUS" "$PROGRAM.new"
        mv "$PROGRAM.new" "$PROGRAM"
        mv "$PREVIOUS.new" "$PREVIOUS"
        restart_if_active
        echo "installed: $(sha256sum "$PROGRAM")"
        ;;
    uninstall)
        echo "This stops the server and removes the program and its units."
        echo "$CONFIG with the keys and the user multilink are kept."
        confirm
        for unit in multilink-server multilink-network; do
            systemctl disable --now "$unit" 2>/dev/null || true
            rm -f "$UNITS/$unit.service"
        done
        rm -f "$PROGRAM" "$PREVIOUS" "$SCRIPT"
        [ ! -d "$(dirname "$SCRIPT")" ] || rmdir "$(dirname "$SCRIPT")"
        systemctl daemon-reload
        echo "removed"
        ;;
    *)
        usage
        exit 2
        ;;
esac
