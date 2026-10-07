# PLANNER A — Part 4 of 10: Git compatibility

Operately document part: 4 of 10. Bound task: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Project: consolidate-and-rename-Fv2fceahwGFkp5eXq5M2oI. Date: 2026-10-07. Evidence labels: REAL (re-read against primary source on 2026-10-07), PARTIAL, ABSENT, UNVERIFIED.

## 1. The decision: BLAKE3 stays canonical

BLAKE3 is the content hash for all iotaDB objects (chunks, manifests, versions). Git uses SHA-1 (with SHA-256 support in newer versions). We do NOT switch iotaDB to SHA-1. Instead, a bidirectional bridge maps between iotaDB objects and git objects.

Rationale:
- BLAKE3 is faster than SHA-1 and collision-resistant (SHA-1 is broken for collision resistance).
- Changing iotaDB's hash would invalidate every existing version hash.
- The bridge is a translation layer, not a storage change.

## 2. The bridge architecture

The bridge is a separate module (iotadb/src/bridge/git.rs) that:
- EXPORT: reads an iotaDB branch and produces a git object database ( loose objects or packfile).
- IMPORT: reads a git repository and produces iotaDB commits/chunks/manifests.

### 2.1 Object mapping

| Git object | iotaDB object | Mapping |
|---|---|---|
| blob (file content) | chunk (content-addressed bytes) | Direct: git blob content = iotaDB chunk bytes |
| tree (directory) | manifest (version with TOC) | Git tree entries = iotaDB version's chunk_hashes + names |
| commit | version with parents + Note | Git commit parents = version.parents; author/committer = Note.author; message = Note.message |
| ref (branch/tag) | ref | Direct: refs/heads/X = refs.get("X") |

### 2.2 Hash mapping

- iotaDB chunk hash = BLAKE3(chunk bytes). Git blob ID = SHA-1("blob " + len + "\0" + content).
- The bridge maintains a bidirectional hash map: Table<Blake3Hash, Sha1Hash> and Table<Sha1Hash, Blake3Hash>.
- On export: compute SHA-1 for each iotaDB chunk, write git blob, record mapping.
- On import: compute BLAKE3 for each git blob, store as iotaDB chunk, record mapping.
- The mapping is persisted in the iotaDB store (a new face: hash_map).

### 2.3 Fidelity guarantees

1. Round-trip equality: git -> iotaDB -> git produces byte-identical git objects (same SHA-1 IDs).
2. Round-trip equality: iotaDB -> git -> iotaDB produces byte-identical iotaDB objects (same BLAKE3 hashes).
3. No content mutation: the bridge never modifies content; it only re-encodes object headers.
4. Ref preservation: all branches and tags survive round-trip.

## 3. What is lossy

1. **HLC timestamps**: Git commits have author_date and committer_date (Unix seconds). iotaDB HLC has (physical_ms, logical). The logical component is lost on export. On import, a new HLC is minted from the git timestamp. This means sub-millisecond ordering is not preserved through git round-trip.

2. **iotaDB-specific metadata**: The TOC (index segments co-located with a version) has no git equivalent. On export, the TOC is dropped. On import, a new TOC is built by re-indexing (or left empty). This means index segments are rebuilt after git import, not preserved.

3. **Face structure**: Git trees are hierarchical (directory/file). iotaDB faces are flat tables (rows, edges, posting, etc.). The bridge maps git tree structure to a single "files" face. The typed faces (rows as structured data, edges as graph) are NOT preserved through git — git sees files, not rows.

4. **Merge metadata**: Git merge commits have two parents. iotaDB merge versions have two parents. The merge metadata (conflict resolutions, route taken) is not preserved — git merge commits carry no structured conflict info.

## 4. Packfile and smart-HTTP import/export

### 4.1 Export to git

The bridge writes a git object database:
1. For each version in the iotaDB branch (walking parents):
   - Write chunks as git blobs.
   - Write version as git tree (chunk names = sequential chunk indices).
   - Write version metadata as git commit (parents, author, message, timestamp).
2. Write refs as git refs.
3. Optionally: git gc to produce packfiles.

### 4.2 Import from git

The bridge reads a git repository:
1. Read git refs.
2. For each commit (walking from refs):
   - Read git tree entries.
   - Read git blobs.
   - Store blobs as iotaDB chunks.
   - Create iotaDB version with parents = git commit parents.
   - Create Note from git author/committer/message/date.
3. Create iotaDB refs from git refs.

### 4.3 Smart-HTTP

The bridge supports git's smart-HTTP protocol for clone/fetch/push:
- Clone: git client fetches objects via HTTP. The bridge serves packfiles generated from iotaDB.
- Push: git client sends packfiles. The bridge parses and imports into iotaDB.
- This requires implementing the git smart-HTTP protocol (receive-pack/upload-pack). The implementation uses the `transport` crate (owner rule: no reqwest).

## 5. Partial clone and large blobs

Git supports partial clone (--filter=blob:none) where blobs are fetched on demand. The bridge supports this: the upload-pack response can omit blobs, and the fetch handler serves them lazily.

For large blobs (> 100 MB), git has a size limit for individual objects in some implementations. The bridge chunks large iotaDB artifacts into git blobs of <= 100 MB each, using git's own convention (no single object exceeds the limit).

## 6. Acceptance test with real git

The acceptance test uses the real git binary:
1. Create an iotaDB branch with N commits, M files.
2. Export to git.
3. Run `git fsck` on the export — must pass (no corruption).
4. Run `git clone` from the export — must succeed.
5. Round-trip: import the clone back into iotaDB.
6. Assert: every iotaDB version hash matches the original.
7. Assert: `git log` on the export shows the same commit graph as `iota log` on the original.

Negative control: modify one byte in a git blob between export and import. The BLAKE3 re-hash on import must detect the mismatch and refuse.

## 7. Comparison to existing bridges (from primary sources)

### 7.1 Omnigraph (ref-omnigraph)

Omnigraph has NO git compatibility (matrix doc B7oxsbIuVr37WjLWEze2mb: "Git compatibility: no, no"). Its storage is Lance datasets with a __manifest; no git object mapping exists. This is a competitive advantage for iotaDB.

### 7.2 Dolt (dolthub/dolt)

Dolt is a SQL database with git-style versioning. It implements the git wire protocol (clone, push, pull). Its storage is prolly trees (content-addressed B-trees). Dolt's approach: the database IS the git repository — branches, merges, diffs are native SQL operations. The bridge maps git objects to prolly tree nodes.

Dolt's fidelity: full round-trip for SQL tables through git. Lossy for SQL-specific types (constraints, triggers) that git doesn't model.

### 7.3 TerminusDB (terminusdb/terminusdb)

TerminusDB is a document/graph database with git-style versioning. It uses a layered architecture: storage layer (content-addressed), revision layer (immutable commits), and reference layer (mutable branches). Its git bridge is via a separate tool (terminusdb-git). TerminusDB stores JSON-LD documents; git sees them as JSON files.

TerminusDB's fidelity: documents round-trip as JSON. Graph structure (edges, constraints) is TerminusDB-specific and not preserved through git.

### 7.4 lakeFS (treeverse/lakeFS)

lakeFS is an object store with git-style versioning. It versions S3 objects using a Merkle tree. Its git bridge (lakefs-git) maps git objects to S3 objects. lakeFS's fidelity: objects round-trip as S3 objects. No structured data (rows, edges) — it versions opaque bytes.

### 7.5 Summary

| Bridge | Storage | What survives git round-trip | What is lossy |
|---|---|---|---|
| Dolt | prolly trees | SQL tables, rows, branches | constraints, triggers |
| TerminusDB | layered documents | JSON-LD documents | graph edges, constraints |
| lakeFS | S3 objects | opaque bytes, branches | everything (no structure) |
| iotaDB (ours) | content-addressed chunks + typed faces | chunks, versions, refs, branches | HLC logical, TOC indexes, face structure |

## 8. Rust type sketches

```rust
pub trait GitBridge {
    fn export_branch(&self, lake: &Lorelake, ref_name: &str, git_dir: &Path) -> Result<ExportReceipt, BridgeError>;
    fn import_repo(&self, git_dir: &Path, lake: &mut Lorelake) -> Result<ImportReceipt, BridgeError>;
    fn serve_clone(&self, lake: &Lorelake, repo_path: &str) -> Result<CloneServer, BridgeError>;
    fn serve_push(&self, lake: &mut Lorelake, repo_path: &str) -> Result<PushServer, BridgeError>;
}

pub struct ExportReceipt {
    pub commits_written: usize,
    pub blobs_written: usize,
    pub trees_written: usize,
    pub refs_written: usize,
    pub git_head: String,  // SHA-1 of the exported HEAD commit
}

pub struct ImportReceipt {
    pub commits_read: usize,
    pub blobs_read: usize,
    pub refs_created: usize,
    pub iotadb_head: String,  // BLAKE3 of the imported HEAD version
}

pub enum BridgeError {
    HashMismatch { expected: String, actual: String },
    InvalidObject { oid: String, reason: String },
    Unsupported { feature: String },
}
```

## 9. Lean theorem STATEMENTS for git bridge

```lean
-- T19: round-trip preserves content
theorem git_round_trip_content
    (lake : Lake) (ref_name : String) :
    let exported = export_branch lake ref_name in
    let imported = import_repo exported in
    ∀ chunk_hash, has_chunk lake chunk_hash ↔ has_chunk imported chunk_hash

-- T20: round-trip preserves commit graph
theorem git_round_trip_commits
    (lake : Lake) (ref_name : String) :
    let exported = export_branch lake ref_name in
    let imported = import_repo exported in
    ∀ version, is_ancestor lake version ref_name ↔
                is_ancestor imported version ref_name
```

Negative controls:
- T19: a round-trip that drops a chunk fails the test.
- T20: a round-trip that reorders parents fails the test.

## 10. Negative controls for the git bridge

1. **fsck clean**: Export an iotaDB branch to git. Run `git fsck --strict`. Must exit 0. Inject a defect that writes a truncated blob. fsck fails. Test goes RED.

2. **round-trip equality**: Export then import. Assert every BLAKE3 hash matches. Inject a defect that re-encodes blobs with CRLF line endings. Hashes differ. Test goes RED.

3. **clone works**: Clone the exported repo with real git. Assert the clone has the same files. Inject a defect that writes invalid packfiles. Clone fails. Test goes RED.

4. **hash mismatch detection**: Modify one byte in a git blob before import. Import must detect BLAKE3 mismatch and refuse. Inject a defect that skips re-hashing. Test goes RED.

5. **ref preservation**: Export a branch with 3 refs (main, feature, tag v1.0). Import. Assert all 3 refs exist with correct heads. Inject a defect that drops tags. Test goes RED.
