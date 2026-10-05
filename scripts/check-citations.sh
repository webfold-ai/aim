#!/usr/bin/env bash
# Check every source citation in RESULT.md against the tree it points at.
#
# Usage: scripts/check-citations.sh
#
# Reads scripts/citations.tsv (one row per cited file, with an optional exact
# line) and fails if any row is missing, if a line is out of range, or if
# RESULT.md names a source path that the manifest does not cover. The reverse
# direction matters as much as the forward one: a report that quietly cites a
# file nobody checked is worse than one that cites nothing.
#
# Roots are read-only checkouts. `ref/` clones live in this worktree and are
# throwaway; the local checkouts are the operator's and are never written to.

set -u -o pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/.." && pwd)"
manifest="$here/citations.tsv"
report="$root/RESULT.md"

declare -A ROOTS=(
	[agentos]="$root/ref/agentos"
	[agents]="$root/ref/agents"
	[artifact-fs]="$root/ref/artifact-fs"
	[arcbox]="$root/ref/arcbox"
	[spin]="$root/ref/spin"
	[agentvfs]="/home/ctown/projects/agentvfs"
	[lorelake]="/home/ctown/projects/screenpipe-lorelake"
	[sangstore]="/home/ctown/projects/rivet-objlog-wt"
	[rivet]="/home/ctown/projects/rivet"
)

checked=0
failed=0

fail() {
	echo "FAIL $1" >&2
	failed=$((failed + 1))
}

while IFS=$'\t' read -r repo path line claim; do
	case "$repo" in ''|'#'*) continue ;; esac
	lookup="${repo%%@*}"
	branch="${repo#*@}"
	base="${ROOTS[$lookup]:-}"
	if [[ -z "$base" ]]; then
		fail "unknown repo '$repo' for $path"
		continue
	fi
	if [[ "$repo" == *@* ]]; then
		# A citation into a branch that is not checked out here.
		if ! git -C "$base" cat-file -e "$branch:$path" 2>/dev/null; then
			fail "$lookup@$branch $path does not exist in that branch (cited as: $claim)"
			continue
		fi
		if [[ "$line" != "0" ]]; then
			lines="$(git -C "$base" show "$branch:$path" | wc -l)"
			if ((line < 1 || line > lines)); then
				fail "$lookup@$branch $path:$line is out of range (file has $lines lines)"
				continue
			fi
		fi
		checked=$((checked + 1))
		continue
	fi
	target="$base/$path"
	if [[ ! -f "$target" ]]; then
		fail "$repo/$path does not exist (cited as: $claim)"
		continue
	fi
	if [[ "$line" != "0" ]]; then
		lines="$(wc -l <"$target")"
		if ((line < 1 || line > lines)); then
			fail "$repo/$path:$line is out of range (file has $lines lines)"
			continue
		fi
		if [[ -z "$(sed -n "${line}p" "$target")" ]]; then
			fail "$repo/$path:$line is a blank line"
			continue
		fi
	fi
	checked=$((checked + 1))
done <"$manifest"

# The reverse direction. Every source-looking path RESULT.md mentions inside
# backticks, with a source extension, must appear in the manifest.
manifest_paths="$(awk -F'\t' '$1 !~ /^#/ {print $1 "/" $2}' "$manifest")"
while read -r cited; do
	[[ -z "$cited" ]] && continue
	# Bare file names (store.rs, block.rs) are covered by a longer path that
	# ends in the same name; only full paths are checked here.
	if [[ "$cited" != */* ]]; then continue; fi
	# This worktree's own files are part of the deliverable, not citations.
	case "$cited" in scripts/*) continue ;; esac
	skip=no
	while read -r known; do
		[[ -z "$known" ]] && continue
		stripped="${cited#ref/}"
		stripped="${stripped#.orchestration/}"
		if [[ "$known" == "$cited" || "$known" == "$stripped" || "$known" == *"/$stripped" ]]; then
			skip=yes
			break
		fi
	done <<<"$manifest_paths"
	if [[ "$skip" == "no" ]]; then
		fail "RESULT.md cites '$cited' and no manifest row covers it"
	fi
done < <(grep -o '`[A-Za-z0-9_./{}$-]*\.[a-z]*`' "$report" | tr -d '`' | sort -u)

echo "citations checked: $checked"
echo "citations failed:  $failed"
if ((failed > 0)); then
	echo "RESULT: FAILED" >&2
	exit 1
fi
echo "RESULT: OK"