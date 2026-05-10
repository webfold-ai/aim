# ── Proxmox connection ──────────────────────────────────────────────────────
variable "proxmox_endpoint" {
  type        = string
  description = "Proxmox VE API URL, e.g. https://pve.example.net:8006/"
}
variable "proxmox_api_token" {
  type        = string
  sensitive   = true
  description = "API token: 'user@realm!tokenid=secret'"
}
variable "proxmox_insecure" {
  type        = bool
  default     = false
  description = "Skip TLS verification for the Proxmox API (self-signed cert)."
}
variable "proxmox_ssh_username" {
  type    = string
  default = "root"
}
variable "proxmox_node" {
  type        = string
  description = "Proxmox node name to create the VM on, e.g. 'pve1'."
}

# ── VM ──────────────────────────────────────────────────────────────────────
# pii-svc is light: a Rust HTTP service + the GLiNER ONNX model (CPU inference). 4 vCPU / 8 GB /
# 40 GB is comfortable; drop to 2 vCPU / 4 GB if you run with PII_NER=false (regex/checksum only).
variable "vm_name" {
  type    = string
  default = "pii-svc"
}
variable "vm_id" {
  type        = number
  default     = 0
  description = "VMID; 0 lets Proxmox assign one."
}
variable "template_id" {
  type        = number
  description = "VMID of a cloud-init-ready Debian/Ubuntu template to clone."
}
variable "vm_cores" {
  type    = number
  default = 4
}
variable "vm_memory_mb" {
  type    = number
  default = 8192
}
variable "vm_disk_gb" {
  type    = number
  default = 40
}
variable "datastore_id" {
  type        = string
  default     = "local-lvm"
  description = "Datastore for the VM disk and the cloud-init drive."
}
variable "snippets_datastore_id" {
  type        = string
  default     = "local"
  description = "A datastore with the 'Snippets' content type enabled (holds the cloud-init user-data)."
}
variable "bridge" {
  type    = string
  default = "vmbr0"
}
variable "vlan_id" {
  type    = number
  default = null
}
variable "ipv4_address" {
  type        = string
  default     = "dhcp"
  description = "'dhcp' or a CIDR like '10.0.20.30/24'."
}
variable "ipv4_gateway" {
  type    = string
  default = null
}
variable "ci_user" {
  type        = string
  default     = "debian"
  description = "cloud-init user (also the Ansible ssh user)."
}
variable "ssh_public_keys" {
  type        = list(string)
  description = "Authorized keys injected via cloud-init."
}

# ── Optional: also provision a Cloudflare R2 bucket (parity with sibling deploy repos; pii-svc
#    itself is stateless and does not need one) ───────────────────────────────
variable "create_r2_bucket" {
  type    = bool
  default = false
}
variable "cloudflare_api_token" {
  type      = string
  default   = ""
  sensitive = true
}
variable "cloudflare_account_id" {
  type    = string
  default = ""
}
variable "r2_bucket_name" {
  type    = string
  default = "pii-svc"
}
variable "r2_location" {
  type        = string
  default     = null
  description = "R2 location hint, e.g. 'APAC' / 'WNAM' / 'WEUR' (optional)."
}
