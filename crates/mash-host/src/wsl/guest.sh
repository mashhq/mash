#!/bin/sh
# Invoked with /bin/sh -eu by the Windows Mash client.
umask 077
mash="$HOME/.local/bin/mash"
service_home="$HOME/.mash/windows-service"
native="$service_home/.mash/service/native"

if [ "$(id -u)" -eq 0 ]; then
    echo "Set a regular default Linux user in this distribution to run Mash." >&2
    exit 1
fi

case "$1" in
    check)
        if [ "$(stat -f -c %T "$HOME")" != ext2/ext3 ]; then
            echo "Use a WSL 2 Linux home on the distribution's ext4 filesystem." >&2
            exit 1
        fi
        if [ ! -x "$mash" ] || [ ! -x "$HOME/.local/bin/mash-server" ] ||
            [ "$("$mash" --version)" != "mash $2" ]; then
            echo "Install the Linux Mash $2 release into ~/.local/bin in this distribution." >&2
            exit 1
        fi
        command -v flock >/dev/null
        id -un
        ;;
    hold)
        # WSL stops the distribution once its last Windows invocation exits.
        # Stay attached to the native owner without taking its lifecycle locks.
        exec 8>"$service_home/wsl.lock"
        if flock -w 5 -E 75 8; then
            # Only the top-level PID in the native owner's state, before
            # the more deeply indented entries for its child processes.
            pid=$(sed -n 's/^  "pid": \([0-9][0-9]*\),$/\1/p' "$native/state.json")
            if [ -z "$pid" ]; then
                echo "Cannot find the native Mash service owner in WSL 2." >&2
                exit 1
            fi
            exec tail --pid="$pid" -f /dev/null
        else
            [ "$?" -eq 75 ]
        fi
        ;;
    start)
        settings="$service_home/.mash/service/.env"
        if [ -f "$settings" ]; then
            address=$(sed -n 's/^MASH_BIND_ADDRESS=//p' "$settings" | tail -n 1)
            case "$address" in
                ''|127.0.0.1) ;;
                *) echo "The WSL 2 Mash service must bind to Linux loopback." >&2; exit 1 ;;
            esac
        fi
        mkdir -p "$service_home"
        HOME="$service_home" MASH_SERVICE_SUPERVISOR=none exec "$mash" services start --runtime native
        ;;
    credential)
        tokens="$service_home/.mash/node.env"
        if [ -f "$tokens" ]; then sed -n 's/^MASH_NODE_TOKEN=//p' "$tokens"; fi
        ;;
    stop)
        HOME="$service_home" MASH_SERVICE_SUPERVISOR=none exec "$mash" services stop
        ;;
    *) exit 2 ;;
esac
