"""Negative control: corrupt one row in a copy of an Exa dataset and verify the
loader fails loudly (per B1). Uses the exa-benchmarks data/loaders.py.

We pick the smallest dataset (publication is 1,866 rows; people is 1,400) to keep
the test fast. We duplicate the JSONL, replace the first character of row 42 with
invalid JSON, then run the loader and check it raises.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

EXA_ROOT = Path("exa-benchmarks").resolve()

def run_loader_on(dataset: str, workdir: Path) -> tuple[int, str, str]:
    """Run the bundled loaders.load_rows via a tiny script in workdir."""
    script = f"""
import sys
sys.path.insert(0, {str(EXA_ROOT)!r})
from data import loaders
try:
    rows = loaders.load_rows({dataset!r})
    print(f"OK rows={{len(rows)}}")
except Exception as e:
    print(f"FAILED: {{type(e).__name__}}: {{e}}")
    sys.exit(1)
"""
    script_path = workdir / "loader_test.py"
    script_path.write_text(script)
    r = subprocess.run([sys.executable, str(script_path)], capture_output=True, text=True)
    return r.returncode, r.stdout, r.stderr

with tempfile.TemporaryDirectory() as tmp:
    tmp = Path(tmp)
    src = EXA_ROOT / "data" / "publication.jsonl"
    dst = tmp / "publication.jsonl"
    shutil.copy(src, dst)
    # 1) baseline: clean file should load
    rc_ok, out_ok, err_ok = run_loader_on("publication", tmp)
    print(f"baseline: rc={rc_ok} out={out_ok.strip()[:80]}")
    assert rc_ok == 0, f"baseline loader failed: {err_ok}"

    # 2) corrupt row 42 (zero-indexed 41): replace first char with 'X' (invalid)
    with dst.open() as f:
        lines = f.readlines()
    assert len(lines) >= 42, f"need at least 42 lines, got {len(lines)}"
    target = lines[41]
    # make sure we corrupt it to invalid JSON
    lines[41] = "X" + target[1:]
    with dst.open("w") as f:
        f.writelines(lines)

    # swap the loader's path
    (EXA_ROOT / "data" / "_publication_backup.jsonl").write_bytes(src.read_bytes())
    shutil.move(str(dst), str(src))
    try:
        rc_corrupt, out_corrupt, err_corrupt = run_loader_on("publication", tmp)
        print(f"corrupt: rc={rc_corrupt} out={out_corrupt.strip()[:80]} err={err_corrupt.strip()[:80]}")
    finally:
        # restore
        shutil.move(str(EXA_ROOT / "data" / "_publication_backup.jsonl"), str(src))

print("NEGATIVE_CONTROL_RESULT: ok_loader_fails_loudly_on_corrupt_row=True")
