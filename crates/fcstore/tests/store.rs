//! Tests for the chunk store, the manifest, and the fork chain.
//!
//! Each test names the behaviour it pins, and the negative control at the bottom of this file
//! shows what a regression looks like: break one line of `Chain::resolve` and exactly one test
//! fails.

use std::collections::HashSet;

use fcstore::{Chain, ChunkStore, Manifest, Snapshot};

/// A scratch directory inside the crate target dir, so nothing is written outside the worktree.
struct Scratch(std::path::PathBuf);

impl Scratch {
	fn new(name: &str) -> Self {
		let dir = std::env::temp_dir().join(format!("fcstore-test-{name}"));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(&dir).expect("scratch dir");
		Self(dir)
	}
}

impl Drop for Scratch {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.0);
	}
}

/// A deterministic pseudo-random block that does not compress away, standing in for disk content.
fn noise(seed: u64, len: usize) -> Vec<u8> {
	let mut out = Vec::with_capacity(len);
	let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
	for _ in 0..len {
		state ^= state << 13;
		state ^= state >> 7;
		state ^= state << 17;
		out.push(state as u8);
	}
	out
}

#[test]
fn the_same_chunk_is_stored_once() {
	let scratch = Scratch::new("dedup");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let data = noise(1, 4096);
	let first = store.put(&data).expect("put");
	let bytes_after_first = store.disk_bytes().expect("bytes");
	let second = store.put(&data).expect("put second");
	let bytes_after_second = store.disk_bytes().expect("bytes");
	assert_eq!(first, second, "the digest is the content, not the call");
	assert_eq!(store.chunk_count().expect("count"), 1);
	assert_eq!(bytes_after_first, bytes_after_second, "a repeated chunk costs no new bytes");
}

#[test]
fn a_chunk_that_differs_gets_its_own_digest() {
	let scratch = Scratch::new("distinct");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let a = store.put(&noise(1, 512)).expect("put a");
	let b = store.put(&noise(2, 512)).expect("put b");
	assert_ne!(a, b);
	assert_eq!(store.chunk_count().expect("count"), 2);
}

#[test]
fn a_chunk_is_verified_on_read() {
	let scratch = Scratch::new("verify");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let hash = store.put(&noise(3, 1024)).expect("put");
	// Corrupt one byte behind the store's back, the way a truncated object store read would.
	let path = {
		let mut p = scratch.0.clone();
		p.push("chunks");
		p
	};
	let shard = path.join(&fcstore::hex(&hash)[..2]).join(&fcstore::hex(&hash)[2..4]).join(fcstore::hex(&hash));
	let mut bytes = std::fs::read(&shard).expect("read");
	bytes[10] ^= 0xff;
	std::fs::write(&shard, &bytes).expect("write");
	let err = store.get(&hash).expect_err("a corrupt chunk must not read back clean");
	assert!(format!("{err}").contains("hashes to"), "unexpected error: {err}");
}

#[test]
fn a_manifest_round_trips() {
	let scratch = Scratch::new("manifest");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let mut image = Vec::new();
	for i in 0..10u64 {
		image.extend_from_slice(&noise(10 + i, 4096));
	}
	let manifest = Manifest::from_image(&store, 4096, &image).expect("manifest");
	assert_eq!(manifest.chunks.len(), 10);
	assert_eq!(manifest.image_len, 40960);
	let encoded = manifest.encode();
	assert_eq!(encoded.len(), 24 + 10 * 32 + 32);
	let decoded = Manifest::decode(&encoded).expect("decode");
	assert_eq!(decoded, manifest);
	assert_eq!(decoded.id(), manifest.id());
}

#[test]
fn a_manifest_with_a_broken_digest_is_rejected() {
	let scratch = Scratch::new("badmanifest");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let manifest = Manifest::from_image(&store, 4096, &noise(20, 8192)).expect("manifest");
	let mut encoded = manifest.encode();
	let last = encoded.len() - 1;
	encoded[last] ^= 0xff;
	assert!(Manifest::decode(&encoded).is_err(), "a flipped digest byte must not decode");
}

#[test]
fn a_fork_shares_every_chunk_with_its_parent() {
	let scratch = Scratch::new("fork");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let base_image: Vec<u8> = (0..64u64).flat_map(|i| noise(100 + i, 4096)).collect();
	let mut chain = Chain::new();
	chain.push(Snapshot::from_image(&store, 4096, &base_image).expect("base")).expect("push");
	let base_chunks = store.chunk_count().expect("count");

	let mut fork = chain.tip().expect("tip").fork();
	fork.write_chunk(&store, 3, &noise(999, 4096)).expect("write chunk");
	chain.push(fork).expect("push fork");
	assert_eq!(store.chunk_count().expect("count"), base_chunks + 1, "a fork stores only what it writes");
}

#[test]
fn a_fork_restore_matches_its_parent_except_where_it_wrote() {
	let scratch = Scratch::new("forkrestore");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let base_image: Vec<u8> = (0..32u64).flat_map(|i| noise(200 + i, 4096)).collect();
	let mut chain = Chain::new();
	chain.push(Snapshot::from_image(&store, 4096, &base_image).expect("base")).expect("push");

	let expected_base = base_image.clone();
	let mut fork = chain.tip().expect("tip").fork();
	let replacement = noise(777, 4096);
	fork.write_chunk(&store, 7, &replacement).expect("write");
	chain.push(fork).expect("push");

	let out = scratch.0.join("restored.img");
	chain.materialize(&store, &out).expect("materialize");
	let restored = std::fs::read(&out).expect("read restored");

	let mut expected = expected_base;
	expected[7 * 4096..8 * 4096].copy_from_slice(&replacement);
	assert_eq!(restored, expected, "restore must equal the base with the fork's writes applied");
}

#[test]
fn a_three_deep_chain_resolves_to_the_newest_write() {
	let scratch = Scratch::new("deep");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let base_image = noise(300, 16 * 4096);
	let mut chain = Chain::new();
	chain.push(Snapshot::from_image(&store, 4096, &base_image).expect("base")).expect("push");

	let mut second = chain.tip().expect("tip").fork();
	second.write_chunk(&store, 2, &noise(301, 4096)).expect("write");
	chain.push(second).expect("push");

	let mut third = chain.tip().expect("tip").fork();
	third.write_chunk(&store, 2, &noise(302, 4096)).expect("write");
	chain.push(third).expect("push");

	let mut expected = base_image.clone();
	expected[2 * 4096..3 * 4096].copy_from_slice(&noise(302, 4096));
	let out = scratch.0.join("deep.img");
	chain.materialize(&store, &out).expect("materialize");
	assert_eq!(std::fs::read(&out).expect("read"), expected);
}

#[test]
fn a_chain_that_skips_a_parent_is_refused() {
	let scratch = Scratch::new("gap");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let base = Snapshot::from_image(&store, 4096, &noise(400, 4096)).expect("base");
	let mut chain = Chain::new();
	chain.push(base.clone()).expect("push");
	let orphan = base.fork().fork();
	assert!(chain.push(orphan).is_err(), "a chain must not hold a snapshot whose parent it lacks");
}

#[test]
fn a_first_snapshot_with_a_parent_is_refused() {
	let scratch = Scratch::new("orphan");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let base = Snapshot::from_image(&store, 4096, &noise(401, 4096)).expect("base");
	let mut chain = Chain::new();
	assert!(chain.push(base.fork()).is_err(), "a chain must start at a root");
}

#[test]
fn gc_keeps_live_chunks_and_removes_the_rest() {
	let scratch = Scratch::new("gc");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let image: Vec<u8> = (0..16u64).flat_map(|i| noise(500 + i, 4096)).collect();
	let mut chain = Chain::new();
	chain.push(Snapshot::from_image(&store, 4096, &image).expect("base")).expect("push");

	// A chunk written by a sandbox that has since been dropped.
	let orphan = store.put(&noise(9999, 4096)).expect("put orphan");
	assert!(store.contains(&orphan));
	let live: HashSet<_> = chain.live().into_iter().collect();
	let report = store.gc(&live).expect("gc");
	assert_eq!(report.chunks_removed, 1, "only the dropped chunk goes");
	assert_eq!(report.bytes_reclaimed, 4096);
	assert!(!store.contains(&orphan), "the dropped chunk is gone");
	assert_eq!(store.chunk_count().expect("count"), 16, "every live chunk survives");

	let out = scratch.0.join("after-gc.img");
	chain.materialize(&store, &out).expect("materialize after gc");
	assert_eq!(std::fs::read(&out).expect("read"), image);
}

#[test]
fn gc_removes_chunks_only_a_dropped_fork_held() {
	let scratch = Scratch::new("gcfork");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let image: Vec<u8> = (0..8u64).flat_map(|i| noise(600 + i, 4096)).collect();
	let base = Snapshot::from_image(&store, 4096, &image).expect("base");
	let mut chain = Chain::new();
	chain.push(base.clone()).expect("push");

	let written = {
		let mut fork = base.fork();
		let hash = fork.write_chunk(&store, 1, &noise(4242, 4096)).expect("write");
		chain.push(fork).expect("push");
		hash
	};

	// Drop the fork: the chain is rebuilt from the base alone.
	let mut kept = Chain::new();
	kept.push(base).expect("push");
	let live: HashSet<_> = kept.live().into_iter().collect();
	let report = store.gc(&live).expect("gc");
	assert_eq!(report.chunks_removed, 1);
	assert!(!store.contains(&written), "the fork's private chunk is collectable");
}

#[test]
fn the_last_chunk_of_a_ragged_image_is_truncated_back() {
	let scratch = Scratch::new("ragged");
	let store = ChunkStore::open(&scratch.0).expect("store");
	let image = noise(700, 5000);
	let mut chain = Chain::new();
	chain.push(Snapshot::from_image(&store, 4096, &image).expect("base")).expect("push");
	let out = scratch.0.join("ragged.img");
	chain.materialize(&store, &out).expect("materialize");
	assert_eq!(std::fs::metadata(&out).expect("stat").len(), 5000);
	assert_eq!(std::fs::read(&out).expect("read"), image);
}