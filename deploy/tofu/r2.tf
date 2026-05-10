# Optional, and almost certainly unnecessary: pii-svc is stateless — the only persistent thing
# is the GLiNER model cache, which is a local Docker volume. This R2 bucket is here purely for
# parity with the sibling deploy repos (databend-deploy / lakehouse-deploy). Leave
# create_r2_bucket = false unless you have a reason to want one.
#
# Set create_r2_bucket = true and provide cloudflare_api_token + cloudflare_account_id to use it.

resource "cloudflare_r2_bucket" "pii_svc" {
  count      = var.create_r2_bucket ? 1 : 0
  account_id = var.cloudflare_account_id
  name       = var.r2_bucket_name
  location   = var.r2_location
}
