#!/bin/sh
# Routes only nginx worker TCP/443 connections through the chai relay WARP interface.
set -e
ip route replace default dev __IFACE__ table __TABLE__
ip rule add fwmark __MARK__ table __TABLE__ priority __PRIORITY__ 2>/dev/null || true
nft delete table inet __NFT_TABLE__ 2>/dev/null || true
nft -f __STATE_DIR__/chai-warp.nft
systemctl try-restart --no-block nginx 2>/dev/null || true
