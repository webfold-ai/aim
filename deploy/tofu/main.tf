# A Proxmox VM to run the pii-svc docker-compose stack.
#
# Flow: clone a cloud-init-ready Debian/Ubuntu template -> cloud-init installs
# Docker + the Compose plugin -> `deploy/ansible` does the rest (sync compose,
# render .env, `docker compose up -d`).
#
# NOTE: the bpg/proxmox resource schema (cpu/disk/initialization blocks, the
# "snippets" datastore requirement for custom user-data) shifts between provider
# minor versions, and may differ from your tascloud-infra/_template/ conventions.
# Treat this as a starting point — `tofu plan` and check the provider docs.

resource "proxmox_virtual_environment_file" "cloud_init" {
  content_type = "snippets"
  datastore_id = var.snippets_datastore_id
  node_name    = var.proxmox_node

  source_raw {
    data      = templatefile("${path.module}/cloud-init.yaml", { hostname = var.vm_name })
    file_name = "${var.vm_name}-cloud-init.yaml"
  }
}

resource "proxmox_virtual_environment_vm" "pii_svc" {
  name      = var.vm_name
  node_name = var.proxmox_node
  vm_id     = var.vm_id != 0 ? var.vm_id : null
  tags      = ["pii-svc", "tascloud", "iac:opentofu"]

  clone {
    vm_id = var.template_id
    full  = true
  }

  agent {
    enabled = true # needs qemu-guest-agent in the template (cloud-init starts it)
  }

  cpu {
    cores = var.vm_cores
    type  = "host"
  }

  memory {
    dedicated = var.vm_memory_mb
  }

  disk {
    datastore_id = var.datastore_id
    interface    = "scsi0"
    size         = var.vm_disk_gb
    discard      = "on"
  }

  network_device {
    bridge  = var.bridge
    vlan_id = var.vlan_id
  }

  initialization {
    datastore_id = var.datastore_id
    interface    = "ide2"

    user_account {
      username = var.ci_user
      keys     = var.ssh_public_keys
    }

    ip_config {
      ipv4 {
        address = var.ipv4_address
        gateway = var.ipv4_address == "dhcp" ? null : var.ipv4_gateway
      }
    }

    user_data_file_id = proxmox_virtual_environment_file.cloud_init.id
  }
}
