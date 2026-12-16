#!/bin/sh
# Removes the chai relay WARP policy routing and nftables table.
set -e
nft delete table inet __NFT_TABLE__ 2>/dev/null || true
ip rule del fwmark __MARK__ table __TABLE__ priority __PRIORITY__ 2>/dev/null || true
ip route flush table __TABLE__ 2>/dev/null || true
