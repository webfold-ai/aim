#!/bin/bash
# Alpine VM on sharednwk (10.6.45.0/24) per recipes/alpine/alpine.recipe.yaml.
# Recipe params: template alpine-3.20-cloudinit, machine q35, bios ovmf, cpu host, agent 1.
# Network: tenant/DMZ segment sharednwk. NOT vmbr0/10.0.101.x (that is hypervisor management).
set -euo pipefail

VMID=9101
NAME=agent-bench
IP=10.6.45.20
GW=10.6.45.1
CIDR=24
VMPW='agentbench-2026'
IMG=/var/lib/vz/template/iso/alpine-v3.20-cloudinit.qcow2

echo "== is the gateway alive on sharednwk? =="
ping -c1 -W1 "$GW" >/dev/null 2>&1 && echo "  $GW responds" || echo "  $GW does NOT respond - gateway must be confirmed before boot"

echo "== is $IP free? =="
ping -c1 -W1 "$IP" >/dev/null 2>&1 && { echo "  $IP IS IN USE - aborting"; exit 1; } || echo "  $IP free"

echo "== fetch alpine 3.20 cloud-init image =="
mkdir -p /var/lib/vz/template/iso
if [ ! -f "$IMG" ]; then
  BASE=https://dl-cdn.alpinelinux.org/alpine/v3.20/releases/cloud
  # 3.20 images are version-PREFIXED (alpine-3.20.10-...), unlike the alpine-vX.Y.Z style. The VM
  # is created with --bios ovmf per the recipe, so take the UEFI cloudinit variant.
  NAME_ASC=$(curl -fsSL "$BASE/" | grep -oE 'alpine-3\.20\.[0-9]+-x86_64-uefi-cloudinit-r0\.qcow2' | sort -V | tail -1)
  [ -n "$NAME_ASC" ] || { echo "  no matching image found"; exit 1; }
  echo "  using $NAME_ASC"
  curl -fsSL -o "$IMG" "$BASE/$NAME_ASC"
fi
ls -lh "$IMG"

echo "== create VM (recipe substrate proxmox-vm) =="
qm destroy "$VMID" --purge 2>/dev/null || true
qm create "$VMID" \
  --name "$NAME" \
  --memory 6144 --cores 4 --sockets 1 \
  --machine q35 \
  --bios ovmf \
  --efidisk0 local-lvm:1,efitype=4m,pre-enrolled-keys=0 \
  --cpu host \
  --net0 virtio,bridge=sharednwk \
  --scsihw virtio-scsi-single \
  --boot order=scsi0 \
  --agent 1=1 \
  --ostype l26

qm importdisk "$VMID" "$IMG" local-lvm
qm set "$VMID" \
  --scsi0 local-lvm:unused0,discard-on-iothread=1,ssd=1 \
  --ciuser root \
  --cipassword "$VMPW" \
  --ipconfig0 "ip=$IP/$CIDR,gw=$GW" \
  --nameserver 8.8.8.8 \
  --onboot 0

echo "== resulting config =="
qm config "$VMID" | grep -E "^(name|memory|cores|machine|bios|cpu|net0|scsi0|agent|ipconfig0)" | head -12

qm start "$VMID"
sleep 5
qm status "$VMID"