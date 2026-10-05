#!/usr/bin/env python3
"""Machine-check every source citation in RESULT.md.

Two checks:

1. STRUCTURAL. Every citation of the form `path:line` or `path:line-line`, where `path` ends in a
   source or documentation suffix, must name a file that exists and a line range that is inside
   that file. Paths are resolved relative to the worktree root.
2. CONTENT. A curated list of load-bearing claims, each with the exact substring that must appear
   at the cited line. These are the claims the verdict rests on; if upstream renames one of them
   the analysis is wrong and this checker says so.

Exit status: 0 when every check passes, 1 on any failure. The negative control is
`tools/check_citations.py --self-test`, which feeds the checker deliberately broken citations and
requires it to fail.

Usage: python3 tools/check_citations.py [RESULT.md]      (default RESULT.md)
       python3 tools/check_citations.py --self-test
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SUFFIXES = (".rs", ".md", ".toml")

# claim -> (citation path relative to the worktree, line, substring that must be on that line)
CONTENT_CLAIMS = [
	("fst is the upstream default term dictionary", "ref/tantivy/src/termdict/mod.rs", 22, 'mod fst_termdict;'),
	("automaton search is the public term-dict surface", "ref/tantivy/src/termdict/mod.rs", 154, "pub fn search"),
	("int terms are order-remapped", "ref/tantivy/src/termdict/mod.rs", 10, "BigEndian"),
	("regex queries are an automaton weight", "ref/tantivy/src/query/regex_query.rs", 78, "specialized_weight"),
	("fuzzy queries are an automaton weight", "ref/tantivy/src/query/fuzzy_query.rs", 182, "specialized_weight"),
	("postings blocks are the bitpacker block length", "ref/tantivy/src/postings/compression/mod.rs", 3, "BitPacker4x::BLOCK_LEN"),
	("bit width is chosen per block", "ref/tantivy/src/postings/compression/mod.rs", 41, "num_bits_strictly_sorted"),
	("skips carry the block max term frequency", "ref/tantivy/src/postings/skip.rs", 32, "encode_block_wand_max_tf"),
	("block max score is derived from the skip reader", "ref/tantivy/src/postings/block_segment_postings.rs", 147, "fn block_max_score"),
	("block wand drives a summing union", "ref/tantivy/src/query/boolean_query/boolean_weight.rs", 691, "block_wand(term_scorers, threshold, callback)"),
	("non summing combiners fall back to the plain union", "ref/tantivy/src/query/boolean_query/boolean_weight.rs", 690, "SUPPORTS_BLOCK_WAND"),
	("doc store blocks are 16 KiB", "ref/tantivy/src/store/mod.rs", 78, "BLOCK_SIZE: usize = 16_384"),
	("lz4 is the default doc store compressor", "ref/tantivy/src/store/compression_lz4_block.rs", 4, "lz4_flex"),
	("log merge policy defaults", "ref/tantivy/src/indexer/log_merge_policy.rs", 21, "min_num_segments: usize"),
	("deletes are ignored by the default merge trigger", "ref/tantivy/src/indexer/log_merge_policy.rs", 15, "1.0f32"),
	("fast fields read through columnar", "ref/tantivy/src/fastfield/readers.rs", 29, "ColumnarReader::open"),
	("tantivy has no ann dependency", "ref/tantivy/Cargo.toml", 140, 'default = ["mmap"'),
	("a split is one bundle object", "ref/quickwit/quickwit/quickwit-storage/src/bundle_storage.rs", 40, "pub struct BundleStorage"),
	("the split footer is found from a fixed trailer", "ref/quickwit/quickwit/quickwit-storage/src/bundle_storage.rs", 162, "SPLIT_FOOTER_TRAILER_NUM_BYTES"),
	("the trailer magic is QWFT", "ref/quickwit/quickwit/quickwit-storage/src/bundle_storage.rs", 158, 'b"QWFT"'),
	("the tail window defaults to 1 MiB", "ref/quickwit/quickwit/quickwit-storage/src/bundle_storage.rs", 165, "DEFAULT_SPLIT_TAIL_WINDOW_NUM_BYTES"),
	("split metadata carries zone and size facts", "ref/quickwit/quickwit/quickwit-metastore/src/split_metadata.rs", 90, "num_docs: usize"),
	("time range drives split pruning", "ref/quickwit/quickwit/quickwit-metastore/src/split_metadata.rs", 100, "time_range"),
	("search merges partial hits at the root", "ref/quickwit/quickwit/quickwit-search/src/root.rs", 910, "partial_hits"),
	("the split footer is range-read from object storage", "ref/quickwit/quickwit/quickwit-search/src/leaf.rs", 143, "split_footer_start"),
]

CITATION = re.compile(r"`([^`\s]+?\.(?:rs|md|toml))(?::(\d+)(?:-(\d+))?)`")

BAD_CITATIONS = [
	("ref/tantivy/src/termdict/mod.rs", 999999),  # a line past the end of the file
	("ref/tantivy/src/does_not_exist.rs", 3),  # a path that is not in the tree
]


def resolve(path: str) -> Path:
	# An absolute citation names a file in a read-only local checkout; a relative one is inside
	# this worktree. A bare `src/foo.rs` is a bug in the document, not a path to search for.
	return Path(path) if path.startswith("/") else ROOT / path


def line_count(path: Path) -> int:
	with path.open("rb") as handle:
		return sum(1 for _ in handle)


def check(text: str, doc_name: str) -> list[str]:
	failures: list[str] = []
	seen = set()
	for path, start, end in CITATION.findall(text):
		start = int(start)
		end = int(end) if end else start
		key = (path, start, end)
		if key in seen:
			continue
		seen.add(key)
		target = resolve(path)
		if not target.is_file():
			failures.append(f"{doc_name}: cited file does not exist: {path}")
			continue
		total = line_count(target)
		if start < 1 or end < start or end > total:
			failures.append(f"{doc_name}: {path}:{start}-{end} is outside the file ({total} lines)")
	for name, path, line, needle in CONTENT_CLAIMS:
		target = resolve(path)
		if not target.is_file():
			failures.append(f"{name}: {path} does not exist")
			continue
		lines = target.read_text(errors="replace").splitlines()
		if line > len(lines) or needle not in lines[line - 1]:
			failures.append(f"{name}: {path}:{line} does not contain {needle!r}")
	return failures


def structural_only(failures: list[str]) -> list[str]:
	return [f for f in failures if "does not contain" not in f]


def self_test() -> int:
	# Negative control: the checker must reject a citation to a line that is out of range and to a
	# file that does not exist. If it accepts either, it is not checking anything.
	failures = structural_only(
		check(
			"see `ref/tantivy/src/termdict/mod.rs:999999` and `ref/tantivy/src/does_not_exist.rs:3`",
			"self-test",
		)
	)
	if len(failures) != 2:
		print(f"NEGATIVE CONTROL FAILED: expected 2 failures, got {len(failures)}: {failures}", file=sys.stderr)
		return 1
	print("negative control ok: the checker rejects a bad line and a missing file")
	return 0


def main() -> int:
	args = [a for a in sys.argv[1:] if not a.startswith("--")]
	if "--self-test" in sys.argv:
		return self_test()
	doc = Path(args[0]) if args else ROOT / "RESULT.md"
	if not doc.is_file():
		print(f"no such document: {doc}", file=sys.stderr)
		return 1
	failures = check(doc.read_text(), doc.name)
	structural = len(CITATION.findall(doc.read_text()))
	print(f"{doc.name}: {structural} structural citations, {len(CONTENT_CLAIMS)} content claims checked")
	for failure in failures:
		print(f"FAIL {failure}", file=sys.stderr)
	print(f"{len(failures)} failures")
	return 1 if failures else 0


if __name__ == "__main__":
	sys.exit(main())