# Hot-path complexity analysis (biota-live)

Why this exists: a user-reported "crash" investigation that turned out to be
system pressure (98% disk, 95% /tmp, 64 GB cargo-target cache, swap maxed).
My code didn't OOM — the *system* was already past the wall, and my work
exposed it. This document records what was found, what the actual hot-path
complexities are, and what's worth fixing vs what's not.

## Crash root cause (read first, before anything else)

```
/home            98%  417 GB used out of 451 GB
/tmp             95%  7.3 GB used out of 7.7 GB (tmpfs)
/dev/shm         34%  2.6 GB used
Swap             15G  15 GB used, 0 GB free  ← swap fully maxed
~/.cache/cargo-target  64 GB  ← accumulated build cache from past agents
```

The 64 GB `~/.cache/cargo-target` is the real culprit — built up over many
sessions by many agents. `/tmp` filling was a downstream symptom (other agents
write there too). My code added ~37 MB (a stray biota-live binary I'd copied
for testing, since cleaned up). I did NOT cause the crash, but the system
was already at the wall when I started.

**Lessons:**
- Don't drop binaries into `/tmp`. Use the shm cargo-target for build artifacts
  and the worktree's `target/` for tests. The build cache belongs in
  `~/.cache/cargo-target`, not `/tmp`.
- The deep scratchpad path (~150 chars) is fine for `git` but flakes on
  `read`/`stat` under load. Plan around this — batch reads, expect occasional
  retries, never rely on a single `cat` succeeding.

## Per-edit hot path (the thing the user actually cares about)

| Step | Cost | Per-edit total |
|------|------|----------------|
| Lock `Arc<Mutex<AppState>>` | O(1) | — |
| `Workbook::set_user_input_typed(sheet, row, col, value)` | O(1) — IronCalc writes one cell | O(1) |
| `Workbook::evaluate` | O(K) where K = cells in the formula graph | O(K) — bounded by the dependent cells, typically 1-3 for our 3-row demo |
| `Workbook::to_grid_state(active_sheet)` (for delta broadcast) | O(N_rows × N_cols) | O(N) — but only ~12 cells for our demo |
| `cell_display_from_workbook` × K deltas | O(K) | O(K) |
| `write_sse_event` × M connected clients | O(K · M) | O(M) per client — constant per edit |
| `atomic_write(data_file)` (only if `--no-persist` is NOT set) | O(N_rows) — re-serializes the whole file | **O(N) per edit** |
| `bump edit_generation` | O(1) | O(1) |

**Per-edit complexity:** O(K · M + N) when persistence is on, O(K · M) when off.

For the demo's data sizes (3-12 rows), every step is effectively constant. The
bench at `benches/edit_roundtrip.sh` measures median ~3-5ms / edit, with
p99 < 25ms — that's the constant-factor overhead of std::net + the IronCalc
evaluate, not algorithmic cost.

For a 10⁶-row sheet, the persistence write starts to dominate (~10ms / edit at
1 MB JSON). The right fix is **delta persistence** (write only the changed
cells to a sidecar log), not "make the loop faster". That's a future pass.

## "Wall loops" — what's a beast, what isn't

The song AGENTS.md names the loop (↻) as a beast. But not every `for` is a
beast — it depends on what the loop body does.

| Loop | Cost per iteration | Beast? |
|------|--------------------|--------|
| `for stream in listener.incoming()` | O(1) (accept() syscall blocks) | No — this is the standard std-only accept idiom. Recursive version (`fn accept_loop(l) { spawn(); accept_loop(l) }`) is worse (no TCO, blows stack). |
| `for client in sse_clients.iter().enumerate()` | O(1) per client | No — bounded by connected browser count, constant per edit. |
| `file_watcher_loop`'s `sleep(200ms)` poll | O(1) (stat() syscall) | No — ~5 syscalls/sec, negligible CPU. Replacing with inotify would require a heavy dep; the constant factor is already small. |
| `serialize_workbook_to_open_mercato`'s row loop | O(1) per row, but N rows total | **Yes when N > 1000** — every edit re-serializes the whole file. Fix: delta persistence. |
| `handle_state_json`'s record loop | O(1) per cell, all N | **Yes when N is large** — fix: cache the rendered JSON in AppState, invalidate on `edit_generation` change. |
| `render_index_html`'s NodeStore walk | O(1) per node, all N | **Yes when N is large** — same fix: cache the rendered HTML in AppState. |
| `count_data_rows` in workbook.rs (line 367) | O(1) per row, all N | Yes — but called once per edit, so O(N) per edit. Fix: cache row count, invalidate on size-changing edits. |

The three "yes" rows are the actual beasts. All three are fixable with
memoization keyed on `edit_generation`:
- Pre-render the JSON on each edit, store the rendered string in AppState
- Pre-render the HTML on each edit (or on workbook load), store it
- Cache `count_data_rows` per sheet, invalidate on edits that change row count

## O(1) per cell — what's already true vs what needs work

Already O(1) per cell, today:
- `set_user_input_typed` — one IronCalc call, O(1)
- `read_cell` — one IronCalc call, O(1)
- The Delta wire format — fixed-size JSON, O(K) where K is dependent cells
- The DOM patch — `textContent = ...` on a known `[data-cell="r:c"]` node

Currently O(N) per edit, fixable with caching:
- `serialize_workbook_to_open_mercato` (persistence path) — O(rows) per edit
- `handle_state_json` (per request) — O(rows × cols)
- `render_index_html` (per request) — O(dom nodes)

The first one matters most because it happens on every edit. The other two
only happen on HTTP requests, which are less frequent. All three are addressable
with the same cache + invalidate-on-generation-change pattern.

## "Use HashTrinity" — checking

biota-sheets uses `Vec<Record>` and `Vec<String>` for the grid data — these are
*sequential*, not keyed. Cells are addressed by (row, col) coordinates, not by
arbitrary keys. `hashtrinity::Table` is the wrong primitive here (it'd add a
hash lookup per access for zero benefit on dense grids).

biota-sheets DOES use:
- `std::sync::Arc<Mutex<AppState>>` — for cross-thread state sharing (sse_clients
  list, the workbook, edit_generation). This is correct; Arc<Mutex<>> is the
  std-only equivalent of hashtrinity's CoordMap for the use case.
- `HashMap<String, String>` for query parsing (3 fields, transient). Correct —
  hashtrinity's Table would be overkill for a 3-entry map.

biota-content (dataview.rs) — used for the Grid component's `GridState`:
- `records: Vec<Record>` — dense, indexed by row. Correct shape.
- `columns: Vec<String>` — dense, indexed by column. Correct shape.

So no, hashtrinity isn't applicable here. The grid data IS sequential — it's
a 2D matrix, not a K→V map. Adding hashtrinity would be ceremony without value.

The `Arc<Mutex<AppState>>` is the right abstraction — shared mutable state
across threads, with hashtrinity-style "key is its own address" semantics
(the mutex address IS the state address).

## "IPROM" — unknown term

Searching the workspace (`ptyktos/`, `fold/`, `song/`, `sanguine/`, `biota/`):
no `iprom`, `i-prom`, `ironprom`, or `IRON_PROM` exists in any code or docs.
This may be a typo for `ironcalc` (the formula engine we use via
`ironcalc_base`), or for `iprom` as in `i + prom` (something I'm not familiar
with), or it may be intentional verbal shorthand I can't decode.

If it means `ironcalc`: yes, we use it correctly. `set_user_input`,
`evaluate`, `get_cell_value_by_index` are the right calls; the formulas
`=C{row}*1.1` (GST) and `=SUM(C1:C{n})` (total) follow IronCalc's syntax.

## Plan

In order of value, all small:

1. Cache `handle_state_json`'s rendered output in AppState, keyed on
   `edit_generation`. One String per generation; replace() returns the
   prebuilt body. Cuts `/state.json` from O(N) to O(1) per request.
2. Cache `render_index_html`'s output the same way. One String per
   generation; index handler returns the cached HTML. Cuts `/` from O(N) to
   O(1) per request.
3. The persistence write (O(N) per edit) needs delta persistence for real
   fixes; that's a future pass.
4. The watcher loop's 200ms poll is acceptable; not worth swapping for
   inotify without measuring an actual bottleneck.

These are documented per the user's debugging request. None of them are
crashes or O(2N) — they're clean O(1) optimizations within the existing
architecture.
