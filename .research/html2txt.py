#!/usr/bin/env python3
"""Strip a downloaded Vespa docs page down to the article body text."""
import html
import re
import sys


def main(path: str) -> None:
	raw = open(path, encoding="utf-8", errors="replace").read()
	raw = re.sub(r"(?s)<(script|style|nav|footer).*?</\1>", " ", raw)
	raw = re.sub(r"(?s)<!--.*?-->", " ", raw)
	raw = re.sub(r"(?s)<(h[1-6])[^>]*>", r"\n\n## ", raw)
	raw = re.sub(r"(?s)</h[1-6]>", "\n", raw)
	raw = re.sub(r"(?s)<(p|li|tr|pre|div|br)[^>]*>", "\n", raw)
	raw = re.sub(r"(?s)<[^>]+>", "", raw)
	raw = html.unescape(raw)
	raw = re.sub(r"[ \t]+", " ", raw)
	raw = re.sub(r"\n[ \t]+", "\n", raw)
	raw = re.sub(r"\n{3,}", "\n\n", raw)
	sys.stdout.write(raw.strip() + "\n")


main(sys.argv[1])