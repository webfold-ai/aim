#!/usr/bin/env bash
# Collect commit count + tree shape for the 25 newest Ptyktos repos. gh api only, read-only.
# Output: one TSV row per repo with the raw numbers the classification is then built from,
# so the classify step can be checked against measurements rather than names.
set -uo pipefail

ORG=ptyktos
SRC=${1:?usage: collect.sh <repos.tsv>}
OUT=${2:?usage: collect.sh <repos.tsv> <out.tsv>}

printf 'repo\tcommits\ttree_entries\tfiles\ttop_level_dirs\tdefault_branch\tarchived\tfork\n' > "$OUT"

head -25 "$SRC" | while IFS=$'\t' read -r name private fork archived pushed stars desc; do
  # total commits, via the pagination Link header on a single page
  commits=$(gh api -i "repos/$ORG/$name/commits?per_page=1" 2>/dev/null \
            | grep -i '^link:' | grep -oE 'page=[0-9]+>; rel="last"' | grep -oE '[0-9]+' | head -1)
  [ -z "$commits" ] && commits=$(gh api "repos/$ORG/$name/commits?per_page=1" --jq 'length' 2>/dev/null | head -1)
  [ -z "$commits" ] && commits=0

  branch=$(gh api "repos/$ORG/$name" --jq '.default_branch' 2>/dev/null | head -1)
  [ -z "$branch" ] && branch=main

  tree=$(gh api "repos/$ORG/$name/git/trees/$branch?recursive=1" 2>/dev/null)
  entries=$(printf '%s' "$tree" | jq '(.tree // []) | length' 2>/dev/null)
  files=$(printf '%s' "$tree" | jq '[.tree[]? | select(.type=="blob")] | length' 2>/dev/null)
  dirs=$(printf '%s' "$tree" | jq '[.tree[]? | select(.type=="tree")] | length' 2>/dev/null)
  truncated=$(printf '%s' "$tree" | jq -r '.truncated // false' 2>/dev/null)
  [ "$truncated" = "true" ] && entries="${entries}+"

  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$name" "$commits" "${entries:-0}" "${files:-0}" "${dirs:-0}" "$branch" "$archived" "$fork" >> "$OUT"
  printf '  %-28s commits=%-5s files=%-5s\n' "$name" "$commits" "${files:-0}" >&2
done

echo "wrote $OUT ($(($(wc -l < "$OUT") - 1)) rows)" >&2