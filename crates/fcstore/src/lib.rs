//! `fcstore` — the smallest object shape that can back a Firecracker microVM sandbox disk.
//!
//! A Firecracker drive is a seekable, sizable file (or a block device node) that the VMM opens
//! with `open(2)` and drives with `read(2)`, `write(2)`, `pwrite(2)`, `fsync(2)` and, when the
//! `discard` drive option is set, `fallocate(FALLOC_FL_PUNCH_HOLE)`. Everything above that call
//! surface is this crate: a content-addressed chunk store, a per-snapshot manifest, and a parent
//! chain that gives block-level copy-on-write fork for a whole sandbox fleet.
//!
//! The shapes are deliberately the ones SangStore's object log already speaks (a stream of
//! immutable, create-if-absent objects, addressed by a content hash, grouped by a manifest that
//! is itself never overwritten), so a chunk here is one objlog segment or one R2/S3 object there.
//!
//! Three operations carry the whole design:
//!
//! * [`ChunkStore::put`] is create-if-absent on the blake3 of the chunk, so a chunk written by
//!   two sandboxes is stored once and the second write is a no-op.
//! * [`Snapshot::fork`] is a new snapshot that points at its parent and carries an empty overlay:
//!   a sandbox clone costs one small manifest, not one image.
//! * [`Chain::resolve`] walks the parent chain from the deepest snapshot back and takes the first
//!   snapshot that names the chunk, which is what makes restore a lookup instead of a merge.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A blake3 digest, 32 bytes, used as the object key everywhere in this crate.
pub type Hash = [u8; 32];

const MANIFEST_MAGIC: &[u8; 8] = b"FCST0001";
const HASH_LEN: usize = 32;

/// Everything that can go wrong in this crate.
#[derive(Debug)]
pub enum Error {
	Io(io::Error),
	Corrupt(String),
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Error::Io(e) => write!(f, "io: {e}"),
			Error::Corrupt(m) => write!(f, "corrupt: {m}"),
		}
	}
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
	fn from(e: io::Error) -> Self {
		Error::Io(e)
	}
}

pub type Result<T> = std::result::Result<T, Error>;

/// Lowercase hex, the same spelling an object store key uses.
pub fn hex(h: &Hash) -> String {
	let mut s = String::with_capacity(64);
	for b in h {
		s.push_str(&format!("{b:02x}"));
	}
	s
}

/// Parse a lowercase hex digest back into a [`Hash`].
pub fn unhex(s: &str) -> Result<Hash> {
	if s.len() != HASH_LEN * 2 {
		return Err(Error::Corrupt(format!("digest is {} chars, want 64", s.len())));
	}
	let mut out = [0u8; HASH_LEN];
	for (i, slot) in out.iter_mut().enumerate() {
		*slot = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
			.map_err(|_| Error::Corrupt(format!("digest char at {i}")))?;
	}
	Ok(out)
}

/// The content-addressed chunk store: one immutable object per distinct blake3.
pub struct ChunkStore {
	root: PathBuf,
}

impl ChunkStore {
	/// Open (creating if absent) a chunk store rooted at `root`.
	pub fn open(root: impl AsRef<Path>) -> Result<Self> {
		let root = root.as_ref().to_path_buf();
		fs::create_dir_all(root.join("chunks"))?;
		Ok(Self { root })
	}

	fn path_for(&self, hash: &Hash) -> PathBuf {
		let h = hex(hash);
		self.root.join("chunks").join(&h[..2]).join(&h[2..4]).join(&h)
	}

	/// Store `data`, returning its digest. A chunk already present is not rewritten, which is
	/// what makes two sandboxes built from the same base image cost the bytes once.
	pub fn put(&self, data: &[u8]) -> Result<Hash> {
		let hash = *blake3::hash(data).as_bytes();
		let path = self.path_for(&hash);
		if path.exists() {
			return Ok(hash);
		}
		if let Some(parent) = path.parent() {
			fs::create_dir_all(parent)?;
		}
		// Write to a temporary name and rename, so a reader never sees a half-written chunk.
		// The rename is the create-if-absent: a racing writer overwrites identical bytes.
		let tmp = path.with_extension(format!("tmp{}", std::process::id()));
		fs::write(&tmp, data)?;
		fs::rename(&tmp, &path)?;
		Ok(hash)
	}

	/// Whether a chunk is present. Callers use this to skip the read entirely.
	pub fn contains(&self, hash: &Hash) -> bool {
		self.path_for(hash).exists()
	}

	/// Fetch a chunk. A missing chunk is a corrupt manifest, not an empty read.
	pub fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
		let path = self.path_for(hash);
		let data = fs::read(&path)?;
		let actual = *blake3::hash(&data).as_bytes();
		if actual != *hash {
			return Err(Error::Corrupt(format!("chunk {hash:?} hashes to {actual:?}")));
		}
		Ok(data)
	}

	/// Number of chunks currently stored, counting files rather than trusting a counter.
	pub fn chunk_count(&self) -> Result<usize> {
		let mut n = 0usize;
		let shards = fs::read_dir(self.root.join("chunks"))?;
		for shard in shards {
			let shard = shard?;
			for fanout in fs::read_dir(shard.path())? {
				let fanout = fanout?;
				for entry in fs::read_dir(fanout.path())? {
					let entry = entry?;
					if entry.path().extension().is_none() {
						n += 1;
					}
				}
			}
		}
		Ok(n)
	}

	/// Bytes held on disk under the store.
	pub fn disk_bytes(&self) -> Result<u64> {
		let mut total = 0u64;
		let mut stack = vec![self.root.join("chunks")];
		while let Some(dir) = stack.pop() {
			for entry in fs::read_dir(dir)? {
				let entry = entry?;
				let meta = entry.metadata()?;
				if meta.is_dir() {
					stack.push(entry.path());
				} else if entry.path().extension().is_none() {
					total += meta.len();
				}
			}
		}
		Ok(total)
	}

	/// Delete every chunk not reachable from `live`. Returns the number of chunks removed and
	/// the bytes they held. This is the garbage collector a sandbox fleet needs: when the last
	/// snapshot referencing a chunk is dropped, so is the chunk.
	pub fn gc(&self, live: &HashSet<Hash>) -> Result<GcReport> {
		let mut report = GcReport::default();
		let mut stack = vec![self.root.join("chunks")];
		while let Some(dir) = stack.pop() {
			for entry in fs::read_dir(dir)? {
				let entry = entry?;
				let meta = entry.metadata()?;
				if meta.is_dir() {
					stack.push(entry.path());
					continue;
				}
				if entry.path().extension().is_some() {
					continue;
				}
				let name = entry.file_name();
				let name = name.to_string_lossy().to_string();
				let hash = unhex(&name)?;
				if !live.contains(&hash) {
					report.chunks_removed += 1;
					report.bytes_reclaimed += meta.len();
					fs::remove_file(entry.path())?;
				}
			}
		}
		Ok(report)
	}
}

/// What a [`ChunkStore::gc`] pass reclaimed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GcReport {
	pub chunks_removed: usize,
	pub bytes_reclaimed: u64,
}

/// The chunk list of one disk image: length, chunk size, and the digest of every chunk in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
	pub image_len: u64,
	pub chunk_size: u32,
	pub chunks: Vec<Hash>,
}

impl Manifest {
	/// The number of chunks an image of `image_len` bytes has at `chunk_size`.
	pub fn chunk_count(image_len: u64, chunk_size: u32) -> usize {
		if chunk_size == 0 {
			return 0;
		}
		image_len.div_ceil(u64::from(chunk_size)) as usize
	}

	/// Split `data` into chunks, store each, and return the manifest.
	pub fn from_image(store: &ChunkStore, chunk_size: u32, data: &[u8]) -> Result<Self> {
		if chunk_size == 0 {
			return Err(Error::Corrupt("chunk size is zero".into()));
		}
		let mut chunks = Vec::with_capacity(Self::chunk_count(data.len() as u64, chunk_size));
		for part in data.chunks(chunk_size as usize) {
			chunks.push(store.put(part)?);
		}
		Ok(Self { image_len: data.len() as u64, chunk_size, chunks })
	}

	/// The digest of the encoded manifest, which is also the snapshot id.
	pub fn id(&self) -> Hash {
		*blake3::hash(&self.encode()).as_bytes()
	}

	/// Encode as `magic | image_len | chunk_size | chunk_count | hashes | digest of all of it`.
	pub fn encode(&self) -> Vec<u8> {
		let mut out = Vec::with_capacity(16 + self.chunks.len() * HASH_LEN + HASH_LEN);
		out.extend_from_slice(MANIFEST_MAGIC);
		out.extend_from_slice(&self.image_len.to_le_bytes());
		out.extend_from_slice(&self.chunk_size.to_le_bytes());
		out.extend_from_slice(&(self.chunks.len() as u32).to_le_bytes());
		for c in &self.chunks {
			out.extend_from_slice(c);
		}
		let digest = blake3::hash(&out);
		out.extend_from_slice(digest.as_bytes());
		out
	}

	/// Decode a manifest, rejecting a bad magic, a truncated body, or a bad trailing digest.
	pub fn decode(bytes: &[u8]) -> Result<Self> {
		if bytes.len() < 24 + HASH_LEN {
			return Err(Error::Corrupt(format!("manifest is {} bytes, too short", bytes.len())));
		}
		if &bytes[..8] != MANIFEST_MAGIC {
			return Err(Error::Corrupt("bad manifest magic".into()));
		}
		let body = &bytes[..bytes.len() - HASH_LEN];
		let want = &bytes[bytes.len() - HASH_LEN..];
		if blake3::hash(body).as_bytes() != want {
			return Err(Error::Corrupt("manifest digest mismatch".into()));
		}
		let image_len = u64::from_le_bytes(body[8..16].try_into().expect("8 bytes"));
		let chunk_size = u32::from_le_bytes(body[16..20].try_into().expect("4 bytes"));
		let count = u32::from_le_bytes(body[20..24].try_into().expect("4 bytes")) as usize;
		if body.len() != 24 + count * HASH_LEN {
			return Err(Error::Corrupt(format!(
				"manifest declares {count} chunks but carries {}",
				body.len() - 24
			)));
		}
		let mut chunks = Vec::with_capacity(count);
		for i in 0..count {
			let off = 24 + i * HASH_LEN;
			chunks.push(body[off..off + HASH_LEN].try_into().expect("32 bytes"));
		}
		Ok(Self { image_len, chunk_size, chunks })
	}
}

/// One snapshot in a fork chain: a manifest, a parent, and the chunks this snapshot replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
	pub manifest: Manifest,
	pub parent: Option<Hash>,
	/// Chunk indices this snapshot changed, mapped to the digest now holding that chunk.
	pub overlay: BTreeMap<u64, Hash>,
}

impl Snapshot {
	/// A base snapshot with no parent, built by chunking `data`.
	pub fn from_image(store: &ChunkStore, chunk_size: u32, data: &[u8]) -> Result<Self> {
		Ok(Self { manifest: Manifest::from_image(store, chunk_size, data)?, parent: None, overlay: BTreeMap::new() })
	}

	/// A snapshot id. It covers the manifest, the parent, and the overlay, so two snapshots with
	/// the same manifest but different overlays are different ids.
	pub fn id(&self) -> Hash {
		let mut out = self.manifest.encode();
		match self.parent {
			Some(p) => {
				out.push(1);
				out.extend_from_slice(&p);
			}
			None => out.push(0),
		}
		out.extend_from_slice(&(self.overlay.len() as u32).to_le_bytes());
		for (idx, hash) in &self.overlay {
			out.extend_from_slice(&idx.to_le_bytes());
			out.extend_from_slice(hash);
		}
		*blake3::hash(&out).as_bytes()
	}

	/// Fork this snapshot. The clone shares every chunk with its parent and writes none, so the
	/// whole cost of starting one more sandbox from a warm base is one manifest.
	pub fn fork(&self) -> Self {
		Self {
			manifest: self.manifest.clone(),
			parent: Some(self.id()),
			overlay: BTreeMap::new(),
		}
	}

	/// Replace chunk `index` with `data`, recording the change in the overlay.
	pub fn write_chunk(&mut self, store: &ChunkStore, index: u64, data: &[u8]) -> Result<Hash> {
		if index >= self.manifest.chunks.len() as u64 {
			return Err(Error::Corrupt(format!("chunk {index} past end of image")));
		}
		let hash = store.put(data)?;
		self.overlay.insert(index, hash);
		Ok(hash)
	}
}

/// A root-first fork chain: the base snapshot and every sandbox forked from it.
#[derive(Debug, Clone, Default)]
pub struct Chain {
	snapshots: Vec<Snapshot>,
}

impl Chain {
	/// An empty chain.
	pub fn new() -> Self {
		Self::default()
	}

	/// Push a snapshot. Only a snapshot whose parent is the current tip (or a root) is accepted,
	/// so a chain can never claim a parent it does not hold.
	pub fn push(&mut self, snapshot: Snapshot) -> Result<()> {
		match self.snapshots.last() {
			None => {
				if snapshot.parent.is_some() {
					return Err(Error::Corrupt("first snapshot must be a root".into()));
				}
			}
			Some(tip) => {
				let want = tip.id();
				if snapshot.parent != Some(want) {
					return Err(Error::Corrupt("snapshot parent is not the chain tip".into()));
				}
			}
		}
		self.snapshots.push(snapshot);
		Ok(())
	}

	/// The snapshots, root first.
	pub fn snapshots(&self) -> &[Snapshot] {
		&self.snapshots
	}

	/// The tip, the snapshot a restore of this chain would produce.
	pub fn tip(&self) -> Option<&Snapshot> {
		self.snapshots.last()
	}

	/// Resolve one chunk index to the digest a restore must fetch: the deepest snapshot that
	/// names it wins, walking back through parents.
	pub fn resolve(&self, index: u64) -> Option<Hash> {
		for snapshot in self.snapshots.iter().rev() {
			if let Some(hash) = snapshot.overlay.get(&index) {
				return Some(*hash);
			}
			if (index as usize) < snapshot.manifest.chunks.len() {
				return Some(snapshot.manifest.chunks[index as usize]);
			}
		}
		None
	}

	/// Every digest a restore of this chain needs. Walking back and stopping at the first
	/// snapshot with a full manifest is what makes this cheap: a fork with three written chunks
	/// on a thousand-chunk base adds three digests.
	pub fn live(&self) -> HashSet<Hash> {
		let mut live = HashSet::new();
		for snapshot in &self.snapshots {
			for chunk in &snapshot.manifest.chunks {
				live.insert(*chunk);
			}
			for hash in snapshot.overlay.values() {
				live.insert(*hash);
			}
		}
		live
	}

	/// Reconstruct the image the tip describes into `out`.
	pub fn materialize(&self, store: &ChunkStore, out: impl AsRef<Path>) -> Result<u64> {
		let tip = self.tip().ok_or_else(|| Error::Corrupt("chain is empty".into()))?;
		let chunk_size = tip.manifest.chunk_size as usize;
		let path = out.as_ref().to_path_buf();
		let file = fs::File::create(&path)?;
		let mut writer = std::io::BufWriter::new(file);
		use std::io::Write;
		let mut written = 0u64;
		for index in 0..Manifest::chunk_count(tip.manifest.image_len, tip.manifest.chunk_size) {
			let hash = self
				.resolve(index as u64)
				.ok_or_else(|| Error::Corrupt(format!("chain does not resolve chunk {index}")))?;
			let data = store.get(&hash)?;
			writer.write_all(&data)?;
			written += data.len() as u64;
		}
		writer.flush()?;
		// The last chunk of an image whose length is not a multiple of the chunk size is
		// truncated back to the recorded image length, because the store holds whole chunks.
		let file = writer.into_inner().map_err(|e| Error::Io(e.into_error()))?;
		if written != tip.manifest.image_len {
			file.set_len(tip.manifest.image_len)?;
		}
		file.sync_all()?;
		Ok(written)
	}
}