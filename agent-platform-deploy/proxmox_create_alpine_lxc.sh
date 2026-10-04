#!/bin/bash
# Alpine LXC on sharednwk (10.6.45.0/24), created from Alpine's own minirootfs tarball.
#
# Why minirootfs and not an aplin/ vztmpl: this PVE has no template repos configured
# (`pveam list` is empty; enterprise repo disabled), its cache holds only
# debian-13-standard, and every alpine cloud qcow2 in the CDN index 404s on GET.
# alpine-minirootfs IS Alpine's primary artifact and downloads fine (HTTP 206 on ranged GET).
# `pct create` accepts a tarball URL as the ostemplate, so this needs no third-party packaging.
set -euo pipefail

CTID=9101
NAME=agent-bench
IP=10.6.45.20
GW=10.6.45.1
CIP=24
ROOTPW='agentbench-2026'
URL=https://dl-cdn.alpinelinux.org/alpine/v3.20/releases/x86_64/alpine-minirootfs-3.20.10-x86_64.tar.gz

echo "== IP check =="
ping -c1 -W1 "$IP" >/dev/null 2>&1 && { echo "  $IP IN USE"; exit 1; } || echo "  $IP free"

echo "== download rootfs =="
mkdir -p /var/lib/vz/template/cache
TAR=/var/lib/vz/template/cache/alpine-minirootfs-3.20.10-x86_64.tar.gz
[ -f "$TAR" ] || curl -fL --retry 3 -o "$TAR" "$URL"
ls -lh "$TAR"

echo "== create container (recipe substrate proxmox-lxc, nesting enabled for Docker) =="
pct destroy "$CTID" 2>/dev/null || true
pct create "$CTID" "$TAR" \
  --hostname "$NAME" \
  --rootfs local-lvm:16 \
  --cores 4 --memory 6144 --swap 512 \
  --unprivileged 1 \
  --features nesting=1,keyctl=1,fuse=1 \
  --net0 "name=eth0,bridge=sharednwk,ip=$IP/$CIP,gw=$GW" \
  --nameserver 8.8.8.8 \
  --onboot 0 \
  --password "$ROOTPW"

echo "== configure from inside the guest =="
pct start "$CTID"
sleep 6

pct exec "$CTID" -- sh -c '
  set -e
  # minirootfs has no networking config, no sshd keys, no DNS wiring
  printf "nameserver 8.8.8.8\n" > /etc/resolv.conf
  sed -i "s/^#\(PermitRootLogin\).*/\1 prohibit-password/" /etc/ssh/sshd_config || true
  apk add --no-cache openssh sudo bash curl docker docker-cli 2>&1 | tail -2
  rc-update add sshd default 2>/dev/null || true
  rc-update add docker default 2>/dev/null || true
  echo "docker: $(docker --version 2>/dev/null || echo MISSING)"
  echo "apk:    $(cat /etc/alpine-release)"
'

echo "== start services and verify from the guest =="
pct exec "$CTID" -- sh -c 'rc-service sshd start; rc-service docker start; sleep 3; docker info 2>&1 | head -3'

pct config "$CTID" | grep -E "^(hostname|rootfs|cores|memory|features|net0)" | head -8
pct status "$CTID"