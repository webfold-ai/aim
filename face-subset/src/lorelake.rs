pub struct Lorelake {
    pub(crate) chunk_size: (usize, usize, usize),
    pub(crate) chunks: ChunkStore,
    pub(crate) manifests: Store<String, Version>,
    pub(crate) refs: Store<String, String>,
    /// version hash → who/when/why. Sparse: an unannotated version is normal, not an error.
    pub(crate) notes: Store<String, Note>,
    /// Ontology row face: `(kind, id)` → chunk hash. **Entities are chunks** — the SyntaxTerm
    /// value lives in `chunks` keyed by BLAKE3 hash of its JSON serialization. The row table
    /// is a name → hash index, no payload duplication. One chunk face, one row face, one
    /// storage layer. Identical entities dedupe for free (the chunk store's `set`-merge).
    pub rows: Table<crate::ontology_types::RowKey, String>,
    /// Ontology edge face: `(from, to)` → `Relationship`. The 5th of sangdb's five faces.
    pub edges: Table<(String, String), crate::ontology_types::Relationship>,
    /// Ontology posting face: token → record id.
    pub posting: Table<String, String>,
    /// Ontology count face: `(dim, key)` → `CountStat`. The B/U accumulator.
    pub counts: Table<crate::ontology_types::RowKey, crate::ontology_types::CountStat>,
    /// Ontology stream face: append-only `OntologyEvent` log.
    pub log: crate::Log<crate::ontology_types::OntologyEvent>,
}

impl Lorelake {
    /// **SANDBOX / FORK: clone the entire store, mutate the clone freely, merge or discard.**
    ///
    /// `Lorelake: Clone` is implemented field-wise: every `Table`, the `ChunkStore`, the `Log`,
    /// all derive `Clone`. So `store.clone()` is the FORK — a deep snapshot of every face
    /// (chunks, rows, edges, posting, counts, log, manifests, refs, notes) that the caller can
    /// mutate in isolation. The two are content-addressed: a chunk on the parent and a chunk
    /// on the fork with the same hash are byte-identical, so dedup is preserved across the
    /// fork.
    ///
    /// **To commit a fork back to the parent:** `store.merge_from(fork)` — folds the fork's
    /// tables into the parent. Last-write-wins on key collision (a fork that re-PUT'd a row
    /// overwrites the parent's version). The fork's event log is appended to the parent's.
    ///
    /// **To discard:** just drop the fork. No side-effects on the parent.
    ///
    /// **Sandbox pattern:**
    /// ```ignore
    /// let base = state.lake.pin().await;          // snapshot read
    /// drop(base);
    /// let mut sandbox = state.lake.write(|l| l.clone()).await;  // fork
    /// sandbox.put_row("user", "alice", &profile); // mutate freely
    /// if validate(&sandbox).await {
    ///     state.lake.write(|l| l.merge_from(sandbox)).await;  // commit
    /// }
    /// // else drop(sandbox) — discarded, parent unchanged
    /// ```
    pub fn merge_from(&mut self, fork: Lorelake) {
        // Chunks: content-addressed, so the merge is monotonic — every chunk on the fork is
        // already deduped by hash. We re-PUT each to ensure the parent sees the fork's additions
        // (cheap when the hash already exists in the parent's chunk store — `set`-merge is a
        // no-op). We walk the fork's `chunks` by hash and `get` each one, then `put_chunk` to
        // the parent. Same dedup; no data lost.
        for (hash, _) in fork.chunks.chunks.iter() {
            let hash = hash.to_string();
            let mut buf = Vec::new();
            if fork.chunks.read_chunk_into(&hash, &mut buf) {
                self.chunks.put_chunk(&buf);
            }
        }
        // Manifests, refs, notes — last-write-wins on key. Content-addressed manifests
        // are dedup-safe (same hash = same bytes); the versioned refs/nots are just
        // `(name, hash)` / `(hash, note)` pairs.
        for (k, v) in fork.manifests.iter() {
            self.manifests.put(k.clone(), v.clone());
        }
        for (k, v) in fork.refs.iter() {
            self.refs.put(k.clone(), v.clone());
        }
        for (k, v) in fork.notes.iter() {
            self.notes.put(k.clone(), v.clone());
        }
        // Ontology row/edge/posting/counts faces — the bulk of the mutation. Last-write-wins
        // on the row key (matches the per-row `put_row` semantics; the parent is unchanged
        // for rows the fork didn't touch, since `put` on an absent key is a no-op-elsewhere).
        for (k, v) in fork.rows.iter() {
            self.rows.put(k.clone(), v.clone());
        }
        for (k, v) in fork.edges.iter() {
            self.edges.put(k.clone(), v.clone());
        }
        for (k, v) in fork.posting.iter() {
            self.posting.put(k.clone(), v.clone());
        }
        for (k, v) in fork.counts.iter() {
            self.counts.put(k.clone(), v.clone());
        }
        // Event log — append the fork's events. The parent's log is unchanged for events the
        // fork didn't emit; replaying the merged log gives a faithful history.
        for event in fork.log.as_slice() {
            self.log.push(event.clone());
        }
    }

    #[must_use]
    pub fn new(min_size: usize, avg_size: usize, max_size: usize) -> Self {
        Lorelake {
            chunk_size: (min_size, avg_size, max_size),
            chunks: ChunkStore::new(),
            manifests: Store::new(),
            refs: Store::new(),
            notes: Store::new(),
            rows: Table::new(),
            edges: Table::new(),
            posting: Table::new(),
            counts: Table::new(),
            log: crate::Log::new(),
        }
    }

    /// Commit `data` under `ref_name`: chunk it, dedup each chunk, chain a new [`Version`] to
    /// whatever `ref_name` currently points at, advance the ref, return the new version's hash.
    pub fn commit(&mut self, ref_name: &str, data: &[u8]) -> String {
        let parents = self.refs.get(&ref_name.to_string()).cloned().into_iter().collect();
        self.commit_onto(ref_name, data, parents)
    }

    /// Commit with explicit parents — the primitive [`commit`](Self::commit) and
    /// [`merge`](Self::merge) are both written in terms of.
    pub fn commit_onto(&mut self, ref_name: &str, data: &[u8], parents: Vec<String>) -> String {
        self.commit_indexed_onto(ref_name, data, &[], parents)
    }

    // ── one artifact: data + co-located indexes ──────────────────────────────────────────────
    //
    // The four methods below are the whole TOC surface. They add no storage: every index segment
    // goes through `ChunkStore::put_chunk`, the same call `commit`'s own data chunks make, so
    // dedup/`absorb`/`fork_ref`/`seal_to_dir`/peer-sync need no change to keep working.

    /// Commit `data` together with its lexical/vector/time indexes — the whole room as ONE
    /// addressed blob, `Version` its footer.
    pub fn commit_indexed(&mut self, ref_name: &str, data: &[u8], indexes: &[IndexInput<'_>]) -> String {
        let parents = self.refs.get(&ref_name.to_string()).cloned().into_iter().collect();
        self.commit_indexed_onto(ref_name, data, indexes, parents)
    }

    /// The one primitive [`commit`](Self::commit), [`commit_onto`](Self::commit_onto) and
    /// [`commit_indexed`](Self::commit_indexed) are all written in terms of — an empty `indexes`
    /// is exactly the pre-TOC behaviour, byte-identical hash included.
    pub fn commit_indexed_onto(
        &mut self,
        ref_name: &str,
        data: &[u8],
        indexes: &[IndexInput<'_>],
        parents: Vec<String>,
    ) -> String {
        let (min, avg, max) = self.chunk_size;
        let chunk_hashes: Vec<String> = chunk(data, min, avg, max).into_iter().map(|c| self.chunks.put_chunk(c)).collect();
        let toc = self.file_segments(data.len(), indexes);
        let version = Version { chunk_hashes, parents, total_bytes: data.len(), toc };
        let hash = version.content_hash();
        self.manifests.put(hash.clone(), version);
        self.refs.put(ref_name.to_string(), hash.clone());
        hash
    }

    /// Address each index segment and lay it out after the data region. `put_chunk`'s fixed point
    /// is what makes an unchanged segment free: identical bytes hash to the identical key, the
    /// store already holds them, nothing is written.
    fn file_segments(&mut self, start: usize, indexes: &[IndexInput<'_>]) -> Vec<IndexSegment> {
        let mut offset = start;
        let mut toc = Vec::with_capacity(indexes.len());
        for input in indexes {
            let hash = self.chunks.put_chunk(input.bytes);
            toc.push(IndexSegment { kind: input.kind, hash, offset, len: input.bytes.len(), zone: input.zone });
            offset += input.bytes.len();
        }
        toc
    }

    /// THE STREAMING LAW applied to the indexes: append `new_data` and file ONE new segment per
    /// face covering only that delta. Every earlier data chunk AND every earlier index segment is
    /// carried forward BY HASH — nothing is re-chunked, nothing is re-indexed — so the work is
    /// O(|Δ|) in the new item, never O(|artifact|). This is what makes "add an item" cheap: the
    /// alternative (rebuild the lexical/vector/time index over the whole corpus) is precisely the
    /// cold full re-scan the streaming law forbids as an operating mode.
    ///
    /// Query-side, a face is then the order-free merge over its segments (`§3`): union for `Lex`,
    /// candidate-union-then-rerank for `Vec`, and for `Time` a zone-map prune first. The earlier
    /// segments' *offsets* move as the data region grows; their *objects* do not, so the
    /// re-layout costs a new manifest (tens of bytes) and zero new chunk bytes.
    ///
    /// `None` when `ref_name` has no version yet — the first commit is
    /// [`commit_indexed`](Self::commit_indexed).
    pub fn append_indexed(&mut self, ref_name: &str, new_data: &[u8], indexes: &[IndexInput<'_>]) -> Option<String> {
        let head = self.resolve_ref(ref_name)?;
        let prev = self.manifests.get(&head)?.clone();
        let (min, avg, max) = self.chunk_size;

        let mut chunk_hashes = prev.chunk_hashes;
        chunk_hashes.extend(chunk(new_data, min, avg, max).into_iter().map(|c| self.chunks.put_chunk(c)));
        let total_bytes = prev.total_bytes + new_data.len();

        let mut toc = Vec::with_capacity(prev.toc.len() + indexes.len());
        let mut offset = total_bytes;
        for seg in prev.toc {
            let len = seg.len;
            toc.push(IndexSegment { offset, ..seg });
            offset += len;
        }
        toc.extend(self.file_segments(offset, indexes));

        let version = Version { chunk_hashes, parents: vec![head], total_bytes, toc };
        let hash = version.content_hash();
        self.manifests.put(hash.clone(), version);
        self.refs.put(ref_name.to_string(), hash.clone());
        Some(hash)
    }

    /// The ONE artifact, assembled: the version's data bytes followed by every co-located index
    /// segment in TOC order. The single-file blob memvid's `.mv2` is — reconstituted from
    /// content-addressed objects rather than stored as a file, so it never stops deduplicating.
    /// `None` if any referenced object is absent (the same all-or-nothing rule
    /// [`checkout`](Self::checkout) applies to data chunks).
    #[must_use]
    pub fn artifact(&self, version_hash: &str) -> Option<Vec<u8>> {
        let version = self.manifests.get(&version_hash.to_string())?;
        let mut out = Vec::with_capacity(version.artifact_len());
        // ONE buffer, reused across every chunk: peak transient RSS is the largest single chunk,
        // not the artifact (which `out` already holds once, by contract).
        let mut buf = Vec::new();
        for h in &version.chunk_hashes {
            if !self.chunks.read_chunk_into(h, &mut buf) {
                return None;
            }
            out.extend_from_slice(&buf);
        }
        for seg in &version.toc {
            if !self.chunks.read_chunk_into(&seg.hash, &mut buf) {
                return None;
            }
            out.extend_from_slice(&buf);
        }
        Some(out)
    }

    /// One index segment's bytes, by TOC position — the read a query performs AFTER pruning has
    /// decided the segment is worth touching.
    #[must_use]
    pub fn read_segment(&self, version_hash: &str, at: usize) -> Option<&Vec<u8>> {
        let seg = self.manifests.get(&version_hash.to_string())?.toc.get(at)?;
        self.chunks.get_chunk(&seg.hash)
    }

    /// Which [`IndexKind::Time`] segments of `version_hash` could hold an item in `[from, to]` —
    /// decided from the TOC's zone maps ALONE, before a single index byte is read or even looked
    /// up.
    ///
    /// This is `proof/Runtime/SangDb.lean`'s `canPrunePartition` applied to a time RANGE instead     CITATION-EXEMPT: sanguine's unmerged branch `origin/sang-data`
    /// of a single value, and it is the SAME predicate, not a second one:
    /// [`partition::PartitionStats::can_match`] called twice. `Ge from` refutes "every item in
    /// this segment is older than the window"; `Le to` refutes "every item is newer". A segment
    /// failing either is provably empty for the window and is skipped entirely — which is why the
    /// prune still holds when its bytes are not present at all.
    #[must_use]
    pub fn time_segments(&self, version_hash: &str, from: u64, to: u64) -> Vec<usize> {
        let Some(version) = self.manifests.get(&version_hash.to_string()) else {
            return Vec::new();
        };
        version
            .segments(IndexKind::Time)
            .into_iter()
            .filter(|(_, s)| s.zone.can_match(Op::Ge, from) && s.zone.can_match(Op::Le, to))
            .map(|(i, _)| i)
            .collect()
    }

    /// The pruned time-range read: consult the zone maps, then read ONLY what pruning could not
    /// rule out. A pruned segment is never passed to [`read_segment`](Self::read_segment) at all —
    /// the same prune-then-scan shape `partition::PartitionedColumn::scan_where` uses for a column.
    #[must_use]
    pub fn read_time_range(&self, version_hash: &str, from: u64, to: u64) -> Vec<&Vec<u8>> {
        self.time_segments(version_hash, from, to)
            .into_iter()
            .filter_map(|at| self.read_segment(version_hash, at))
            .collect()
    }

    /// Is `ancestor` reachable from `descendant` by walking parents?
    ///
    /// The fast-forward test. Follows *every* parent, not just the first, so a merge's second
    /// lineage counts as ancestry — otherwise re-receiving a branch you already merged would
    /// look like divergence forever. Delegates to the one shared walk
    /// ([`is_ancestor_in`]); this method's own copy of the BFS was the second.
    #[must_use]
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> bool {
        let parents_of = |h: &str| self.manifests.get(&h.to_string()).map(|v| v.parents.clone());
        is_ancestor_in(parents_of, ancestor, descendant)
    }

    /// Fold another lake into this one — the union of two members' stores.
    ///
    /// This is `Federation.lean`'s `federation_reconstructed` made operational: a federation's
    /// content is exactly the union of its members', and content-addressing is what makes that
    /// union safe to take blindly. Chunks and manifests are immutable and keyed by their own
    /// hash, so absorbing cannot invalidate anything already held; only the *ref* layer is
    /// mutable, and it gets the same fast-forward rule [`receive`](Self::receive) applies.
    ///
    /// Nothing of ours is lost: a ref only this lake knows about survives, and a ref where we
    /// are ahead is left where it is. Returns what happened per contended ref, so a caller can
    /// tell "picked up their work" from "we have diverged and something must merge".
    pub fn absorb(&mut self, other: &Lorelake) -> Vec<(String, Received)> {
        for (hash, bytes) in other.chunks.chunks.iter() {
            if !self.chunks.has_chunk(hash) {
                self.chunks.put_chunk(bytes);
            }
        }
        // ── and the chunks `other` holds only as a BACKING ────────────────────────────────────
        //
        // A lake from [`load_from_dir`] holds ZERO resident bytes by design — it registers hashes
        // and reads each chunk at its coordinate when asked (`ChunkStore::read_chunk_into`). The
        // loop above sees an empty map on such a peer, so absorbing from a shared directory used to
        // carry the manifests and the refs and NOT the content: `resolve_ref` fast-forwarded and
        // the following `checkout` returned `None`. The bytes are materialized here rather than the
        // backing being copied, because `self` must still serve the version after `other` and its
        // directory are gone — a borrowed path is not a chunk.
        let mut buf = Vec::new();
        for (hash, _) in other.chunks.backed.iter() {
            let hash = hash.to_string();
            if !self.chunks.has_chunk(&hash) && other.chunks.read_chunk_into(&hash, &mut buf) {
                self.chunks.put_chunk(&buf);
            }
        }
        for (hash, version) in other.manifests.iter() {
            if self.manifests.get(&hash.to_string()).is_none() {
                self.manifests.put(hash.to_string(), version.clone());
            }
        }
        for (hash, note) in other.notes.iter() {
            if self.notes.get(&hash.to_string()).is_none() {
                self.notes.put(hash.to_string(), note.clone());
            }
        }

        let mut outcomes = Vec::new();
        let incoming: Vec<(String, String)> = other
            .refs
            .iter()
            .map(|(n, h)| (n.to_string(), h.clone()))
            .collect();
        for (name, theirs) in incoming {
            let outcome = match self.resolve_ref(&name) {
                None => {
                    self.refs.put(name.clone(), theirs);
                    Received::FastForwarded
                }
                Some(ours) if ours == theirs => Received::AlreadyHave,
                Some(ours) if self.is_ancestor(&theirs, &ours) => Received::AlreadyHave,
                Some(ours) if self.is_ancestor(&ours, &theirs) => {
                    self.refs.put(name.clone(), theirs);
                    Received::FastForwarded
                }
                Some(ours) => Received::Diverged { ours, theirs },
            };
            outcomes.push((name, outcome));
        }
        outcomes
    }

    /// Point a ref at an existing version — `git branch <name> <commit>`.
    ///
    /// Without this a second writer has no way to *start* from a shared point: it can restore the
    /// content of a version, but its own ref stays unset, so its first commit is parentless and
    /// [`merge_base`](Self::merge_base) finds nothing in common. The parent link is what makes two
    /// writers a divergence rather than two unrelated histories.
    ///
    /// `false` when the version is unknown, so a typo cannot leave a ref pointing at nothing.
    pub fn fork_ref(&mut self, new_ref: &str, from_version: &str) -> bool {
        if self.manifests.get(&from_version.to_string()).is_none() {
            return false;
        }
        self.refs.put(new_ref.to_string(), from_version.to_string());
        true
    }

    /// The most recent common ancestor of two versions — the base a three-way merge needs.
    ///
    /// Without it a merge cannot tell an *addition* from a *deletion*: "present on one side only"
    /// means "they added it" if it is absent from the base and "we deleted it" if it is present,
    /// and those want opposite outcomes.
    ///
    /// Breadth-first from `a`, so the first ancestor of `b` that it reaches is the nearest one.
    /// `None` when the two have no shared history at all, which is a valid state — two lakes that
    /// were never related — and the caller then merges against an empty base.
    #[must_use]
    pub fn merge_base(&self, a: &str, b: &str) -> Option<String> {
        let mut b_ancestors: Store<String, bool> = Store::new();
        let mut stack = vec![b.to_string()];
        while let Some(hash) = stack.pop() {
            if b_ancestors.has(&hash) {
                continue;
            }
            b_ancestors.mark(hash.clone());
            if let Some(version) = self.manifests.get(&hash) {
                stack.extend(version.parents.iter().cloned());
            }
        }

        let mut seen: Store<String, bool> = Store::new();
        let mut queue = std::collections::VecDeque::from(vec![a.to_string()]);
        while let Some(hash) = queue.pop_front() {
            if seen.has(&hash) {
                continue;
            }
            seen.mark(hash.clone());
            if b_ancestors.has(&hash) {
                return Some(hash);
            }
            if let Some(version) = self.manifests.get(&hash) {
                queue.extend(version.parents.iter().cloned());
            }
        }
        None
    }

    /// Reconcile two versions into one that descends from both.
    ///
    /// This is the operation federation needs and content-addressing cannot supply on its own.
    /// Chunks and manifests converge for free — identical content is literally the same object —
    /// but a ref is a mutable pointer, and two peers who both commit onto `A` produce `B1` and
    /// `B2` with no version below both. Without a merge the only resolutions are "pick one and
    /// discard the other's work" or "diverge permanently".
    ///
    /// `data` is the reconciled content, which the *caller* computes: lorelake stores versions,
    /// it does not know what merging two documents means. For TechDocs that is a workspace-level
    /// union; for a model checkpoint it is something else entirely.
    ///
    /// Fast-forwards instead of merging when one side is already an ancestor of the other —
    /// recording a merge there would add a version that changes nothing.
    pub fn merge(
        &mut self,
        ref_name: &str,
        ours: &str,
        theirs: &str,
        data: &[u8],
        note: Note,
    ) -> String {
        if self.is_ancestor(theirs, ours) {
            // Already have their work.
            self.refs.put(ref_name.to_string(), ours.to_string());
            return ours.to_string();
        }
        if self.is_ancestor(ours, theirs) {
            // Pure fast-forward: their history contains ours.
            self.refs.put(ref_name.to_string(), theirs.to_string());
            return theirs.to_string();
        }
        let hash = self.commit_onto(ref_name, data, vec![ours.to_string(), theirs.to_string()]);
        self.notes.put(hash.clone(), note);
        hash
    }

    /// Commit with a message — the annotated form of [`commit`](Self::commit).
    ///
    /// Returns the version hash exactly as `commit` does. When the content is unchanged the hash
    /// is the same one as before, and the note *replaces* the old one: re-saving an unchanged
    /// document with a new message updates why it looks that way, it does not fork history.
    pub fn commit_with(&mut self, ref_name: &str, data: &[u8], note: Note) -> String {
        let hash = self.commit(ref_name, data);
        self.notes.put(hash.clone(), note);
        hash
    }

    /// Commit only if the content actually differs from what `ref_name` points at.
    ///
    /// `commit` always chains a new [`Version`], because the parent is part of the content hash:
    /// saving identical bytes twice dedups every *chunk* but still records a second version. For
    /// bulk data that is right — each commit is a distinct snapshot in time. For a document
    /// being autosaved it is not: history fills with entries that changed nothing, and the real
    /// edits become impossible to find.
    ///
    /// This is `git commit` declining an empty commit. `None` means nothing changed.
    pub fn commit_if_changed(
        &mut self,
        ref_name: &str,
        data: &[u8],
        note: Note,
    ) -> Option<String> {
        if let Some(head) = self.resolve_ref(ref_name) {
            if self.checkout(&head).is_some_and(|current| current == data) {
                return None;
            }
        }
        Some(self.commit_with(ref_name, data, note))
    }

    /// Attach or replace a version's annotation.
    pub fn annotate(&mut self, version_hash: &str, note: Note) {
        self.notes.put(version_hash.to_string(), note);
    }

    #[must_use]
    pub fn note(&self, version_hash: &str) -> Option<&Note> {
        self.notes.get(&version_hash.to_string())
    }

    /// `git log` — walk a ref's parent chain, newest first.
    ///
    /// The walk is bounded by a seen-set, not by trust: a manifest store assembled from peer
    /// sync ([`register_version`](Self::register_version)) or read off disk could contain a
    /// cycle, and a history view must not hang on one.
    #[must_use]
    pub fn log(&self, ref_name: &str) -> Vec<LogEntry> {
        let Some(head) = self.resolve_ref(ref_name) else {
            return Vec::new();
        };
        self.log_from(&head)
    }

    /// The same walk from an arbitrary version — the history *as of* some point.
    #[must_use]
    pub fn log_from(&self, version_hash: &str) -> Vec<LogEntry> {
        let mut out = Vec::new();
        let mut seen: Store<String, bool> = Store::new();
        let mut cursor = Some(version_hash.to_string());
        while let Some(hash) = cursor {
            if seen.has(&hash) {
                break;
            }
            seen.mark(hash.clone());
            let Some(version) = self.manifests.get(&hash) else {
                break;
            };
            out.push(LogEntry {
                version: hash.clone(),
                parent: version.parent().cloned(),
                total_bytes: version.total_bytes,
                note: self.note(&hash).cloned(),
            });
            // First parent only: a linear log follows the mainline (git's `HEAD^1`).
            cursor = version.parent().cloned();
        }
        out
    }

    /// Reconstruct the bytes for a version — concatenate its chunks in order.
    #[must_use]
    pub fn checkout(&self, version_hash: &str) -> Option<Vec<u8>> {
        let version = self.manifests.get(&version_hash.to_string())?;
        let mut out = Vec::with_capacity(version.total_bytes);
        let mut buf = Vec::new();
        for h in &version.chunk_hashes {
            if !self.chunks.read_chunk_into(h, &mut buf) {
                return None;
            }
            out.extend_from_slice(&buf);
        }
        Some(out)
    }

    /// The exact chunk-level delta between two versions.
    #[must_use]
    pub fn diff(&self, from_hash: &str, to_hash: &str) -> Option<Diff> {
        let from = self.manifests.get(&from_hash.to_string())?;
        let to = self.manifests.get(&to_hash.to_string())?;
        // Set difference over hashtrinity `Store` (O(1) probe membership), not BTreeSet's
        // O(log n): build the `to` side as a set, then scan `from` against it.
        let mut to_set: Store<&String, bool> = Store::new();
        for h in &to.chunk_hashes {
            to_set.mark(h);
        }
        let added: Vec<String> = to.chunk_hashes
            .iter()
            .filter(|h| !from.chunk_hashes.contains(h))
            .cloned()
            .collect();
        let removed: Vec<String> = from.chunk_hashes
            .iter()
            .filter(|h| !to_set.has(h))
            .cloned()
            .collect();
        let shared = from.chunk_hashes.iter().filter(|h| to_set.has(h)).count();
        Some(Diff { added, removed, shared })
    }

    #[must_use]
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    #[must_use]
    pub fn resolve_ref(&self, ref_name: &str) -> Option<String> {
        self.refs.get(&ref_name.to_string()).cloned()
    }

    /// Every ref name currently stored — the S3 `ListBuckets`/`ListObjects` primitive. Pure scan
    /// of the `refs` table's keys (the same `Table::keys` the row face already exposes).
    #[must_use]
    pub fn list_refs(&self) -> Vec<String> {
        self.refs.iter().map(|(k, _)| k.to_string()).collect()
    }

    /// Delete a ref (the S3 `DeleteObject` primitive). The version manifest and chunks it pointed
    /// at remain in the store (content-addressed: they might be shared with other refs) — only the
    /// named pointer is removed, so `resolve_ref` returns `None` afterwards.
    pub fn delete_ref(&mut self, ref_name: &str) -> bool {
        self.refs.remove(&ref_name.to_string()).is_some()
    }

    // ── peer-sync primitives ─────────────────────────────────────────────────────────────────
    //
    // `commit`/`checkout`/`diff` above are the LOCAL-only surface. These four methods are the
    // "multi-peer sync, not built this wave" gap this crate's own module doc named — grounded in
    // `Federation.lean`'s `federation_reconstructed` ("the whole state is the tuple of member-
    // projected states — nothing lives above the members"): a federation's shared content is
    // exactly the UNION of every peer's own chunk store, no central authority needed for the data
    // itself. Content-addressing makes that union trivially safe — [`Self::put_chunk`] is the
    // SAME `set`-merge fixed point [`commit`](Self::commit) already uses locally, applied to a
    // chunk that arrived over the wire instead of from local chunking. Native implementation
    // instantiating the cited theorem's abstraction; not itself a new Lean proof.

    /// Store a chunk received from a peer, deduped the same way a local commit's own chunks are
    /// (putting bytes already present is a no-op — the `set`-merge fixed point). Returns the
    /// chunk's hash for the caller to compare against what the peer claimed it was.
    pub fn put_chunk(&mut self, data: &[u8]) -> String {
        self.chunks.put_chunk(data)
    }

    /// Whether every chunk hash in `hashes` is already present locally — a received [`Version`]
    /// manifest is only safe to [`register_version`](Self::register_version) once this is true
    /// for its `chunk_hashes` (otherwise [`checkout`](Self::checkout) would fail partway through
    /// on a chunk nobody's sent yet).
    #[must_use]
    pub fn has_all_chunks(&self, hashes: &[String]) -> bool {
        hashes.iter().all(|h| self.chunks.has_chunk(h))
    }

    /// Register a [`Version`] manifest received from a peer, verifying its CLAIMED hash matches
    /// its actual content (rejecting a corrupted or spoofed manifest — `false`) before advancing
    /// `ref_name` to it. Returns `false` without changing anything if the hash doesn't match, or
    /// if any referenced chunk isn't present yet (see [`has_all_chunks`](Self::has_all_chunks) —
    /// call it first; this method doesn't buffer/retry, it's the caller's job to hold a manifest
    /// until its chunks have all arrived).
    pub fn register_version(&mut self, ref_name: &str, claimed_hash: &str, version: Version) -> bool {
        matches!(
            self.receive(ref_name, claimed_hash, version),
            Received::FastForwarded | Received::AlreadyHave
        )
    }

    /// Accept a peer's version and say what happened to the ref.
    ///
    /// [`register_version`](Self::register_version) used to advance the ref unconditionally,
    /// which meant a peer sending an *older* version silently rewound you — a lost update with
    /// no error anywhere. This is the `git push` rule instead: the manifest is always stored
    /// (it is immutable, content-addressed, and cheap — keeping it is what lets a later
    /// [`merge`](Self::merge) reach it), but the ref only moves forward.
    ///
    /// [`Received::Diverged`] is the case federation cannot resolve by itself: both sides have
    /// commits the other lacks. The caller reconciles the content and calls `merge`.
    pub fn receive(&mut self, ref_name: &str, claimed_hash: &str, version: Version) -> Received {
        if version.content_hash() != claimed_hash {
            return Received::Rejected;
        }
        if !self.has_all_chunks(&version.chunk_hashes) {
            return Received::Rejected;
        }
        self.manifests.put(claimed_hash.to_string(), version);

        let Some(current) = self.resolve_ref(ref_name) else {
            self.refs.put(ref_name.to_string(), claimed_hash.to_string());
            return Received::FastForwarded;
        };
        if current == claimed_hash || self.is_ancestor(claimed_hash, &current) {
            return Received::AlreadyHave;
        }
        if self.is_ancestor(&current, claimed_hash) {
            self.refs.put(ref_name.to_string(), claimed_hash.to_string());
            return Received::FastForwarded;
        }
        Received::Diverged { ours: current, theirs: claimed_hash.to_string() }
    }

    /// The full [`Version`] manifest for a hash, when known — a peer-sync sender reads this to
    /// build the wire message [`register_version`](Self::register_version) expects on the other
    /// end.
    #[must_use]
    pub fn get_version(&self, version_hash: &str) -> Option<&Version> {
        self.manifests.get(&version_hash.to_string())
    }

    /// A chunk's raw bytes, when known locally — a peer-sync sender reads this to broadcast the
    /// chunks a new [`commit`](Self::commit) actually introduced (not the whole chunk store every
    /// time).
    #[must_use]
    pub fn get_chunk_bytes(&self, hash: &str) -> Option<&Vec<u8>> {
        self.chunks.get_chunk(hash)
    }

    /// Whether `hash` is resident in RAM or backed by a file on disk.
    #[must_use]
    pub fn has_chunk(&self, hash: &str) -> bool {
        self.chunks.has_chunk(hash)
    }

    /// Register a chunk as present on disk under `dir` without reading its bytes into RAM.
    /// Startup calls this per file in the chunks directory; reads resolve on demand via
    /// [`read_chunk_into`].
    pub fn mark_backed(&mut self, hash: &str, dir: &std::path::Path) {
        self.chunks.mark_backed(hash, dir);
    }

    /// Read one chunk into `buf`, from RAM if resident and otherwise from its backing file.
    /// Returns `false` when the chunk is neither resident nor backed.
    #[must_use]
    pub fn read_chunk_into(&self, hash: &str, buf: &mut Vec<u8>) -> bool {
        self.chunks.read_chunk_into(hash, buf)
    }

    /// All known chunk hashes (resident + backed, deduped).
    pub fn iter_hashes(&self) -> impl Iterator<Item = &String> {
        self.chunks.iter_hashes()
    }

    // ── peer-first fetch (Mesh-LLM artifact transfer pattern) ─────────────────────────────

    /// Which chunk hashes from `hashes` are not yet present locally — the caller's shopping list
    /// for peer-fetch or an external fallback.
    #[must_use]
    pub fn missing_chunks(&self, hashes: &[String]) -> MissingChunks {
        let mut needed = Vec::new();
        let mut already_have = 0usize;
        for h in hashes {
            if self.chunks.has_chunk(h) {
                already_have += 1;
            } else {
                needed.push(h.clone());
            }
        }
        MissingChunks { needed, already_have }
    }

    /// The full inventory for a version — compact response a peer-fetch handshake returns so the
    /// caller knows what chunks are available from this peer before requesting them.
    #[must_use]
    pub fn get_inventory(&self, version_hash: &str) -> Option<PeerInventory> {
        let version = self.manifests.get(&version_hash.to_string())?;
        let mut available = Vec::with_capacity(version.chunk_hashes.len());
        for h in &version.chunk_hashes {
            if self.chunks.has_chunk(h) {
                available.push(h.clone());
            }
        }
        Some(PeerInventory {
            version_hash: version_hash.to_string(),
            chunk_hashes: available,
            total_bytes: version.total_bytes,
        })
    }

    /// Peer-first artifact transfer: try fetching each missing chunk from a peer-provided source
    /// via `peer_get` (a closure the caller wires to transport/crate::get), falling back to
    /// `external_get` for any chunk the peer doesn't have.
    ///
    /// Ported from Mesh-LLM's `MESH_LLM_ARTIFACT_TRANSFER`: workers fetch missing package
    /// artifacts from the coordinating mesh node before falling back to normal resolution.
    /// The closure shape keeps this module transport-agnostic (no direct dep on `crate::get`).
    #[cfg(feature = "native")]
    pub async fn peer_fetch<FPeer, FExt, FutP, FutE>(
        &mut self,
        version_hash: &str,
        peer_base_url: &str,
        peer_get: FPeer,
        external_get: FExt,
    ) -> bedrock_http::Result<()>
    where
        FPeer: Fn(String) -> FutP,
        FExt: Fn(String) -> FutE,
        FutP: Future<Output = bedrock_http::Result<Vec<u8>>>,
        FutE: Future<Output = bedrock_http::Result<Vec<u8>>>,
    {
        let version = self.manifests.get(&version_hash.to_string())
            .ok_or_else(|| bedrock_http::Error::Parse(format!("unknown version: {version_hash}")))?
            .clone();
        let missing = self.missing_chunks(&version.chunk_hashes);
        if missing.needed.is_empty() {
            return Ok(());
        }
        for hash in &missing.needed {
            let peer_url = format!("{peer_base_url}/chunks/{hash}");
            let chunk_bytes = match peer_get(peer_url).await {
                Ok(data) => {
                    let actual = to_hex(&blake3(&data));
                    if actual != *hash {
                        return Err(bedrock_http::Error::Parse(format!(
                            "peer chunk hash mismatch: expected {hash}, got {actual}"
                        )));
                    }
                    data
                }
                Err(_) => {
                    let ext_url = format!("{peer_base_url}/external/{hash}");
                    external_get(ext_url).await?
                }
            };
            self.put_chunk(&chunk_bytes);
        }
        Ok(())
    }
}
