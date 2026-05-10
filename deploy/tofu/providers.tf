terraform {
  required_version = ">= 1.6" # OpenTofu 1.6+ / Terraform 1.6+

  required_providers {
    proxmox = {
      source  = "bpg/proxmox"
      version = "~> 0.66" # pin & verify the resource schema for the version you use
    }
    cloudflare = {
      source  = "cloudflare/cloudflare"
      version = "~> 4.40" # only used when create_r2_bucket = true
    }
  }
}

provider "proxmox" {
  endpoint  = var.proxmox_endpoint  # e.g. "https://pve.example.net:8006/"
  api_token = var.proxmox_api_token # e.g. "tofu@pve!pii-svc=00000000-0000-0000-0000-000000000000"
  insecure  = var.proxmox_insecure

  # Some bpg/proxmox operations (uploading snippets, disk import) connect to the
  # node over SSH — ensure your agent has the key, or set username/password here.
  ssh {
    agent    = true
    username = var.proxmox_ssh_username
  }
}

provider "cloudflare" {
  api_token = var.cloudflare_api_token != "" ? var.cloudflare_api_token : null
}
