#!/bin/sh
# Forced SSH command for the local chai relay_rotate key.
case "${SSH_ORIGINAL_COMMAND:-status}" in
    status)
        curl -sS --max-time 5 --interface __IFACE__ https://www.cloudflare.com/cdn-cgi/trace 2>/dev/null \
            | grep -E "^(ip|loc|warp)="
        ;;
    rotate)
        exec __ROTATE_SCRIPT__
        ;;
    *)
        echo "unsupported command" >&2
        exit 2
        ;;
esac
