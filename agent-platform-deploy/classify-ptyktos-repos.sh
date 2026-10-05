#!/usr/bin/env bash
# Second pass: classify customer-facing vs infra from evidence in the tree, not from the
# repo name. A repo is customer-facing if it carries a user-facing entry point:
#   - a web bundle (index.html, *.tsx/jsx, static/, public/)
#   - a Dockerfile that EXPOSES a port (an internal image with no EXPOSE is not a service)
#   - a package.json "bin" field (a shippable CLI)
# Everything else is infra/library.
set -uo pipefail
ORG=ptyktos
METRICS=${1:?metrics.tsv}
OUT=${2:?out.tsv}

printf 'repo\tweb_entry\tui_files\tdockerfile_exposes\thas_bin\tverdict\tevidence\n' > "$OUT"

tail -n +2 "$METRICS" | while IFS=$'\t' read -r name commits entries files dirs branch archived fork; do
  tree=$(gh api "repos/$ORG/$name/git/trees/$branch?recursive=1" 2>/dev/null)
  # Drop vendored / generated trees first. Without this, syndesi scored "customer-facing"
  # purely because it vendors zoetrope's web/wasm/index.html.
  paths=$(printf '%s' "$tree" \
    | jq -r '.tree[]? | select(.type=="blob") | .path' 2>/dev/null \
    | grep -vE '^(vendor|node_modules|third[_-]party|target|dist|build)/')

  web_entry=$(printf '%s\n' "$paths" | grep -cE '(^|/)index\.html$|(^|/)vite\.config\.|(^|/)next\.config\.' || true)
  ui_files=$(printf '%s\n' "$paths" | grep -cE '\.(tsx|jsx|vue|svelte)$' || true)
  dockerfile=$(printf '%s\n' "$paths" | grep -E '(^|/)Dockerfile' | head -1)
  exposes=0
  if [ -n "$dockerfile" ]; then
    gh api "repos/$ORG/$name/contents/$dockerfile" --jq '.content' 2>/dev/null \
      | base64 -d 2>/dev/null | grep -qi '^EXPOSE' && exposes=1
  fi
  has_bin=$(gh api "repos/$ORG/$name/contents/package.json" --jq '.content' 2>/dev/null \
            | base64 -d 2>/dev/null | jq -r 'if .bin then "yes" else "no" end' 2>/dev/null)
  [ -z "$has_bin" ] && has_bin="no"

  if [ "$web_entry" -gt 0 ] || [ "$ui_files" -gt 0 ] || [ "$exposes" -eq 1 ]; then
    verdict=customer-facing
  else
    verdict=infra
  fi
  evidence="web_entry=$web_entry ui_files=$ui_files dockerfile_exposes=$exposes has_bin=$has_bin"

  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$name" "$web_entry" "$ui_files" "$exposes" "$has_bin" "$verdict" "$evidence" >> "$OUT"
  printf '  %-26s %s\n' "$name" "$verdict" >&2
done

echo "wrote $OUT" >&2