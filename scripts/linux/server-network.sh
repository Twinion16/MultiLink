#!/bin/sh
# Forwarding and NAT for multilink-server (Linux, nftables).
#
# Prints every change first and asks before making it. Everything it adds is
# in one nftables table of its own; "remove" deletes that table and restores
# the previous forwarding setting. Rules of other programs are never touched.
set -eu

TABLE="multilink"
FORWARD="/proc/sys/net/ipv4/ip_forward"
STATE="${MULTILINK_STATE_DIR:-/run/multilink-network}/ip_forward.before"

usage() {
    cat <<'USAGE'
Usage: server-network.sh show|apply|remove [options]

  show     print the rules without changing anything
  apply    print the rules, ask, then add or replace them
  remove   print the changes, ask, then undo them

  --wan NAME      interface towards the internet (needed for show and apply)
  --tunnel NAME   tunnel interface (default multilink0)
  --subnet CIDR   tunnel network (default 10.77.0.0/24)
  --yes           do not ask
USAGE
}

fail() {
    echo "error: $1" >&2
    exit 1
}

confirm() {
    [ "$ASSUME_YES" = 1 ] && return 0
    printf 'Make these changes? Type "yes": '
    read -r answer || answer=""
    [ "$answer" = "yes" ] || fail "nothing was changed"
}

rules() {
    # The first two lines make applying twice replace the table in one step.
    cat <<RULES
table inet $TABLE
delete table inet $TABLE
table inet $TABLE {
    chain input {
        type filter hook input priority filter; policy accept;
        iifname "$TUNNEL" ct state established,related accept
        iifname "$TUNNEL" icmp type echo-request accept
        iifname "$TUNNEL" drop comment "clients do not reach this machine"
    }
    chain forward {
        type filter hook forward priority filter; policy accept;
        iifname "$TUNNEL" oifname "$WAN" ip saddr $SUBNET jump outgoing
        iifname "$WAN" oifname "$TUNNEL" ct state established,related jump incoming
        iifname "$TUNNEL" drop
        oifname "$TUNNEL" drop
    }
    chain outgoing {
        tcp flags syn tcp option maxseg size set rt mtu
        accept
    }
    chain incoming {
        tcp flags syn tcp option maxseg size set rt mtu
        accept
    }
    chain postrouting {
        type nat hook postrouting priority srcnat; policy accept;
        ip saddr $SUBNET oifname "$WAN" masquerade
    }
}
RULES
}

[ $# -ge 1 ] || { usage; exit 2; }
ACTION="$1"
shift
WAN=""
TUNNEL="multilink0"
SUBNET="10.77.0.0/24"
ASSUME_YES=0
while [ $# -gt 0 ]; do
    case "$1" in
        --yes) ASSUME_YES=1; shift; continue ;;
        --wan|--tunnel|--subnet) [ $# -ge 2 ] || fail "$1 needs a value" ;;
        *) usage; exit 2 ;;
    esac
    case "$1" in
        --wan) WAN="$2" ;;
        --tunnel) TUNNEL="$2" ;;
        --subnet) SUBNET="$2" ;;
    esac
    shift 2
done

# These values become part of the rules.
for name in "$TUNNEL" "$WAN"; do
    case "$name" in *[!A-Za-z0-9._-]*) fail "invalid interface name" ;; esac
    [ "${#name}" -le 15 ] || fail "interface name is too long"
done
[ -n "$TUNNEL" ] || fail "--tunnel is empty"
case "$SUBNET" in
    *[!0-9./]*|*/*/*) fail "invalid subnet" ;;
    *.*.*.*/*) ;;
    *) fail "invalid subnet" ;;
esac

case "$ACTION" in
    show|apply)
        [ -n "$WAN" ] || fail "--wan is missing, for example --wan eth0"
        [ "$WAN" != "$TUNNEL" ] || fail "--wan and --tunnel are the same"
        echo "# echo 1 > $FORWARD   (now: $(cat "$FORWARD"))"
        echo "# nft -f - with:"
        rules
        [ "$ACTION" = apply ] || exit 0
        [ -e "/sys/class/net/$WAN" ] || fail "interface $WAN does not exist"
        rules | nft --check -f -
        confirm
        # Rules first: nothing is forwarded without them.
        rules | nft -f -
        if [ ! -e "$STATE" ]; then
            mkdir -p "$(dirname "$STATE")"
            cat "$FORWARD" > "$STATE"
        fi
        echo 1 > "$FORWARD"
        echo "done"
        ;;
    remove)
        echo "# nft delete table inet $TABLE"
        [ ! -e "$STATE" ] || echo "# echo $(cat "$STATE") > $FORWARD"
        confirm
        if [ -e "$STATE" ]; then
            cat "$STATE" > "$FORWARD"
            rm "$STATE"
        fi
        if nft list table inet "$TABLE" >/dev/null 2>&1; then
            nft delete table inet "$TABLE"
        fi
        echo "done"
        ;;
    *)
        usage
        exit 2
        ;;
esac
