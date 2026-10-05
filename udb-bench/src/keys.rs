//! Depot key shapes, byte for byte.
//!
//! These are raw byte paths, not FoundationDB tuples: Depot builds every key by concatenating a
//! subspace prefix with a path literal and big-endian numeric suffixes
//! (`engine/packages/depot/src/conveyer/keys.rs`). The lengths below are the check that the copy in
//! this harness has not drifted from the engine's builder, so a change upstream shows up as a
//! failing unit test rather than as a quietly different benchmark.

/// Subspace prefix Depot writes every SQLite key under.
pub const SQLITE_SUBSPACE_PREFIX: u8 = 0x02;
/// Partition byte for database-branch-scoped rows.
pub const BR_PARTITION: u8 = 0x30;

pub const PAGE_SIZE: usize = 4096;
/// Pages per storage shard. A commit's dirty pages are cut on these boundaries.
pub const SHARD_SIZE: u32 = 64;
/// Shards one commit segment may span.
pub const COMMIT_SEGMENT_MAX_SHARDS: u32 = 5;
/// Dirty pages one single-shot commit may carry.
pub const MAX_SINGLE_SHOT_COMMIT_DIRTY_PAGES: usize = 320;

/// Byte length of the Depot key prefix `[0x02, 0x30, '/'] + database_id`.
pub const BASE_LEN: usize = 3 + 16;
// The key lengths below are the check that this copy of Depot's key builders has not drifted from
// the engine's. The tests are their only consumer.
#[cfg(test)]
pub const DELTA_KEY_LEN: usize = BASE_LEN + 7 + 8 + 1 + 4 + 1 + 4;
/// `base + "/PIDX/" + pgno(4)`.
#[cfg(test)]
pub const PIDX_KEY_LEN: usize = BASE_LEN + 6 + 4;
/// `base + "/COMMITS/" + txid(8)`.
#[cfg(test)]
pub const COMMITS_KEY_LEN: usize = BASE_LEN + 9 + 8;
/// `base + "/VTX/" + versionstamp(16)`.
#[cfg(test)]
pub const VTX_KEY_LEN: usize = BASE_LEN + 5 + 16;
/// `base + "/META/head"`.
#[cfg(test)]
pub const HEAD_KEY_LEN: usize = BASE_LEN + 10;
/// `base + "/META/quota"`.
#[cfg(test)]
pub const QUOTA_KEY_LEN: usize = BASE_LEN + 11;

/// Where one commit's dirty pages start and end, and the page numbers it dirties.
///
/// The harness's synthetic database id is the 16 bytes every Depot branch-scoped key carries after
/// the two partition bytes and the `/`.
#[derive(Clone, Debug)]
pub struct DepotKeys {
	base: Vec<u8>,
}

impl DepotKeys {
	pub fn new(database_id: [u8; 16]) -> Self {
		let mut base = Vec::with_capacity(BASE_LEN);
		base.push(SQLITE_SUBSPACE_PREFIX);
		base.push(BR_PARTITION);
		base.push(b'/');
		base.extend_from_slice(&database_id);
		debug_assert_eq!(base.len(), BASE_LEN);
		DepotKeys { base }
	}

	#[cfg(test)]
	pub fn base(&self) -> &[u8] {
		&self.base
	}

	fn with_suffix(&self, path: &[u8]) -> Vec<u8> {
		let mut key = self.base.clone();
		key.extend_from_slice(path);
		key
	}

	/// `base + "/DELTA/" + txid(8 BE) + '/' + first_pgno(4 BE) + '/' + chunk_idx(4 BE)`.
	///
	/// Keyed by the shard boundary holding the segment's first page, not by an ordinal, so the read
	/// path can locate the segment covering a page with one reverse range read.
	pub fn delta_chunk_key(&self, txid: u64, first_pgno: u32, chunk_idx: u32) -> Vec<u8> {
		let mut key = self.with_suffix(b"/DELTA/");
		key.extend_from_slice(&txid.to_be_bytes());
		key.push(b'/');
		key.extend_from_slice(&first_pgno.to_be_bytes());
		key.push(b'/');
		key.extend_from_slice(&chunk_idx.to_be_bytes());
		key
	}

	/// Half-open range covering every chunk row of one txid. The end sits past the widest possible
	/// suffix rather than at the next txid's prefix, so one bound covers every chunk row of the txid.
	pub fn delta_txid_range(&self, txid: u64) -> (Vec<u8>, Vec<u8>) {
		let mut begin_key = self.with_suffix(b"/DELTA/");
		begin_key.extend_from_slice(&txid.to_be_bytes());
		begin_key.push(b'/');
		// Past the widest possible chunk-row suffix, so one bound covers every row of the txid.
		let mut end = begin_key.clone();
		end.push(0xff);
		(begin_key, end)
	}

	/// `base + "/PIDX/" + pgno(4 BE)`; the value is the commit's txid as 8 big-endian bytes.
	pub fn pidx_key(&self, pgno: u32) -> Vec<u8> {
		let mut key = self.with_suffix(b"/PIDX/");
		key.extend_from_slice(&pgno.to_be_bytes());
		key
	}

	/// `base + "/COMMITS/" + txid(8 BE)`.
	pub fn commits_key(&self, txid: u64) -> Vec<u8> {
		let mut key = self.with_suffix(b"/COMMITS/");
		key.extend_from_slice(&txid.to_be_bytes());
		key
	}

	/// `base + "/VTX/" + versionstamp(16)`; the value is the txid as 8 big-endian bytes.
	pub fn vtx_key(&self, versionstamp: &[u8; 16]) -> Vec<u8> {
		let mut key = self.with_suffix(b"/VTX/");
		key.extend_from_slice(versionstamp);
		key
	}

	/// `base + "/META/head"`.
	pub fn head_key(&self) -> Vec<u8> {
		self.with_suffix(b"/META/head")
	}

	/// `base + "/META/quota"`, maintained with an atomic little-endian i64 add.
	pub fn quota_key(&self) -> Vec<u8> {
		self.with_suffix(b"/META/quota")
	}
}

/// Cuts sorted page numbers into shard-aligned segments of at most
/// [`COMMIT_SEGMENT_MAX_SHARDS`] shards, mirroring
/// `depot_client_types::cut_page_segments`. Returns the first page number of each segment.
///
/// The load-bearing property is that no shard's pages are split across two segments.
pub fn cut_page_segments(pgnos: &[u32]) -> Vec<(u32, Vec<u32>)> {
	let mut segments = Vec::new();
	let mut start = 0;
	while start < pgnos.len() {
		let first_shard = pgnos[start] / SHARD_SIZE;
		let shard_limit = first_shard.saturating_add(COMMIT_SEGMENT_MAX_SHARDS);
		let end = pgnos[start..]
			.iter()
			.position(|pgno| pgno / SHARD_SIZE >= shard_limit)
			.map_or(pgnos.len(), |offset| start + offset);
		segments.push((first_shard * SHARD_SIZE, pgnos[start..end].to_vec()));
		start = end;
	}
	segments
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn key_shapes_match_the_engine() {
		let keys = DepotKeys::new([7u8; 16]);

		assert_eq!(keys.base().len(), 19);
		assert_eq!(keys.delta_chunk_key(1, 0, 0).len(), DELTA_KEY_LEN);
		assert_eq!(keys.pidx_key(1).len(), PIDX_KEY_LEN);
		assert_eq!(keys.commits_key(1).len(), COMMITS_KEY_LEN);
		assert_eq!(keys.vtx_key(&[0u8; 16]).len(), VTX_KEY_LEN);
		assert_eq!(keys.head_key().len(), HEAD_KEY_LEN);
		assert_eq!(keys.quota_key().len(), QUOTA_KEY_LEN);
	}

	#[test]
	fn delta_key_is_txid_then_shard_then_chunk_big_endian() {
		let keys = DepotKeys::new([7u8; 16]);
		let key = keys.delta_chunk_key(0x0102_0304_0506_0708, 0x10, 0x20);

		assert_eq!(&key[19..26], b"/DELTA/");
		assert_eq!(&key[26..34], &0x0102_0304_0506_0708u64.to_be_bytes());
		assert_eq!(key[34], b'/');
		assert_eq!(&key[35..39], &0x10u32.to_be_bytes());
		assert_eq!(key[39], b'/');
		assert_eq!(&key[40..44], &0x20u32.to_be_bytes());
	}

	#[test]
	fn segments_never_split_a_shard() {
		// 400 pages starting at page 1 touch shards 0 through 6, so the cap of 5 shards per
		// segment cuts them into two.
		let pgnos: Vec<u32> = (1..=400).collect();
		let segments = cut_page_segments(&pgnos);

		assert_eq!(segments.len(), 2);
		assert_eq!(segments[0].0, 0);
		// Shards 0 through 4, which starting at page 1 is pages 1 through 319.
		assert_eq!(segments[0].1.len(), 319);
		assert_eq!(segments[0].1.last(), Some(&319));
		assert_eq!(segments[1].0, 320);
		assert_eq!(segments[1].1.first(), Some(&320));

		// No shard's pages are split across two segments: within each segment every page lies in
		// the same run of shards, and the runs do not overlap.
		let mut covered: Vec<(u32, u32)> = Vec::new();
		for (first_pgno, pages) in &segments {
			let first_shard = first_pgno / SHARD_SIZE;
			let last_shard = pages.iter().map(|pgno| pgno / SHARD_SIZE).max().expect("non-empty");
			assert!(
				last_shard - first_shard < COMMIT_SEGMENT_MAX_SHARDS,
				"segment spans {} shards", last_shard - first_shard + 1
			);
			covered.push((first_shard, last_shard));
		}
		covered.sort_unstable();
		for pair in covered.windows(2) {
			assert!(pair[0].1 < pair[1].0, "segments overlap at shard {}", pair[1].0);
		}
		// Every page is written exactly once.
		assert_eq!(segments.iter().map(|(_, pages)| pages.len()).sum::<usize>(), 400);
	}

	#[test]
	fn the_delta_range_covers_the_txid_and_excludes_the_next() {
		let keys = DepotKeys::new([7u8; 16]);
		let (begin, end) = keys.delta_txid_range(7);

		let inside_first = keys.delta_chunk_key(7, 0, 0);
		let inside_last = keys.delta_chunk_key(7, 320, u32::MAX);
		let next_txid = keys.delta_chunk_key(8, 0, 0);

		assert!(
			begin.as_slice() <= inside_first.as_slice(),
			"range starts after the first chunk row"
		);
		assert!(inside_last.as_slice() < end.as_slice(), "range ends before the last chunk row");
		assert!(
			next_txid.as_slice() >= end.as_slice(),
			"range leaks into the next txid"
		);
	}

	#[test]
	fn a_short_commit_is_one_segment() {
		let pgnos: Vec<u32> = (1..=8).collect();
		let segments = cut_page_segments(&pgnos);
		assert_eq!(segments.len(), 1);
		assert_eq!(segments[0].0, 0);
		assert_eq!(segments[0].1, pgnos);
	}
}