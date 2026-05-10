locals {
  vm_ips = try(flatten(proxmox_virtual_environment_vm.pii_svc.ipv4_addresses), [])
  vm_ip  = try([for ip in local.vm_ips : ip if ip != "127.0.0.1"][0], null)
}

output "vm_id" {
  value = proxmox_virtual_environment_vm.pii_svc.vm_id
}

output "vm_name" {
  value = proxmox_virtual_environment_vm.pii_svc.name
}

output "vm_ipv4" {
  description = "First non-loopback IPv4 the guest agent reports (needs the agent enabled + qemu-guest-agent running)."
  value       = coalesce(local.vm_ip, "(agent not ready — check the Proxmox console)")
}

output "ansible_inventory_line" {
  description = "Paste under [pii-svc] in deploy/ansible/inventory.ini"
  value       = format("%s ansible_host=%s ansible_user=%s", var.vm_name, coalesce(local.vm_ip, "<vm-ip>"), var.ci_user)
}

output "r2_bucket" {
  value = var.create_r2_bucket ? cloudflare_r2_bucket.pii_svc[0].name : null
}

output "r2_s3_endpoint" {
  description = "S3 endpoint for the R2 bucket above (only when create_r2_bucket = true; pii-svc is stateless so this is just here for parity with the sibling deploy repos)."
  value       = var.create_r2_bucket ? "https://${var.cloudflare_account_id}.r2.cloudflarestorage.com" : null
}
