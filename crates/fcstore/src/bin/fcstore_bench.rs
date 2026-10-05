//! `fcstore-bench` — SYNTHETIC measurement of the chunk store against a whole-image baseline.
//!
//! Nothing here touches a microVM, KVM, S3, or RustFS. It measures three things on one machine in
//! one process, each against a baseline computed in the same run:
//!
//! 1. Chunking and storing a disk-shaped image at 4 KiB, 64 KiB and 1 MiB, against the baseline
//!    of storing the same image as a single chunk (the "no chunking, no dedup" case). Reported as
//!    stored bytes and as MiB/s of hashing.
//! 2. Dedup ratio of the store on a synthetic image with a realistic shape (a large repeated
//!    region, a large zero region, and unique noise), against 1.0 for an image with no repetition.
//! 3. Fork cost: adding one sandbox to a warm base, against restoring the base from scratch.
//!
//! The image is generated, not read from a rootfs, so every number here is SYNTHETIC and is only
//! a statement about the chunk layer, never about Firecracker.

use std::time::Instant;

use fcstore::{Chain, ChunkStore, Snapshot};

/// Build a disk-shaped synthetic image: a repeated region, a zeroed region, and unique noise.
fn synth_image(len: usize) -> Vec<u8> {
	let mut out = Vec::with_capacity(len);
	let mut state = 0x243f_6a88_85a3_08d3u64;
	let mut next = || {
		state ^= state << 13;
		state ^= state >> 7;
		state ^= state << 17;
		state as u8
	};
	// A quarter of the image is one repeated 64 KiB region, as a base layer's unchanged files would be.
	let repeat = noise(0xabcd, 64 * 1024);
	while out.len() < len / 4 {
		out.extend_from_slice(&repeat);
	}
	// An eighth is zeros, as sparse or never-written regions would be.
	while out.len() < len * 3 / 8 {
		out.push(0);
	}
	// The rest is unique noise.
	while out.len() < len {
		out.push(next());
	}
	out.truncate(len);
	out
}

/// Unique noise, the baseline image with no repetition at all.
fn noise(seed: u64, len: usize) -> Vec<u8> {
	let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
	let mut out = Vec::with_capacity(len);
	for _ in 0..len {
		state ^= state << 13;
		state ^= state >> 7;
		state ^= state << 17;
		out.push(state as u8);
	}
	out
}

/// A short unique prefix so each region differs from its neighbours.
fn noisy_variant(seed: u64, len: usize) -> Vec<u8> {
	let mut out = Vec::with_capacity(len);
	out.extend_from_slice(&seed.to_le_bytes());
	out.extend_from_slice(&noise(seed, len.saturating_sub(8)));
	out
}

fn store_image(store: &ChunkStore, chunk_size: usize, image: &[u8]) -> (f64, usize) {
	let start = Instant::now();
	let manifest = fcstore::Manifest::from_image(store, chunk_size as u32, image)
		.expect("chunk and store image");
	let secs = start.elapsed().as_secs_f64();
	let _ = manifest;
	(secs, image.len() / chunk_size.max(1))
}

fn main() {
	let args: Vec<String> = std::env::args().collect();
	let mib: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(256);
	let root = args.get(2).map(String::as_str).unwrap_or("fcstore-bench-data");

	let image_len = mib * 1024 * 1024;
	println!("# fcstore-bench (SYNTHETIC, local filesystem, no VM involved)");
	println!("# image: {mib} MiB generated in process, root {root}");

	// 1. Chunking cost against the single-chunk baseline.
	println!();
	println!("## chunk and store, against a single-chunk baseline");
	println!("chunk_size\tchunks\tstored_MiB\tlogical_MiB\tratio\tMiB_per_s\tbaseline_MiB_per_s");
	let dedup_image = synth_image(image_len);
	for chunk_size in [1024 * 1024usize, 64 * 1024, 4096] {
		let dir = format!("{root}/chunksize-{chunk_size}");
		let _ = std::fs::remove_dir_all(&dir);
		let store = ChunkStore::open(&dir).expect("open store");
		let (secs, chunks) = store_image(&store, chunk_size, &dedup_image);
		let stored = store.disk_bytes().expect("bytes");
		let mib_per_s = (dedup_image.len() as f64 / (1024.0 * 1024.0)) / secs;
		let baseline = if chunk_size == 1024 * 1024 {
			mib_per_s
		} else {
			0.0
		};
		println!(
			"{}\t{}\t{:.1}\t{:.1}\t{:.3}\t{:.0}\t{:.0}",
			chunk_size,
			chunks,
			stored as f64 / (1024.0 * 1024.0),
			image_len as f64 / (1024.0 * 1024.0),
			stored as f64 / image_len as f64,
			mib_per_s,
			baseline
		);
		let _ = std::fs::remove_dir_all(&dir);
	}

	// 2. Dedup ratio against a unique-noise image, at the chunk size a shard would pick.
	println!();
	println!("## dedup ratio at 64 KiB chunks, against a unique-noise baseline");
	println!("image\tlogical_MiB\tstored_MiB\tratio\tbaseline_ratio");
	for (name, image) in [
		("synthetic-disk", &dedup_image),
		("unique-noise", &noise(0x5eed, image_len)),
	] {
		let dir = format!("{root}/dedup-{name}");
		let _ = std::fs::remove_dir_all(&dir);
		let store = ChunkStore::open(&dir).expect("open store");
		let _ = fcstore::Manifest::from_image(&store, 64 * 1024, image).expect("chunk");
		let stored = store.disk_bytes().expect("bytes");
		println!(
			"{}\t{:.1}\t{:.1}\t{:.3}\t{:.3}",
			name,
			image.len() as f64 / (1024.0 * 1024.0),
			stored as f64 / (1024.0 * 1024.0),
			stored as f64 / image.len() as f64,
			1.0
		);
		let _ = std::fs::remove_dir_all(&dir);
	}

	// 3. Fork cost against a full restore of the base.
	println!();
	println!("## fork cost against restoring the base, 1 MiB chunks");
	let dir = format!("{root}/fork");
	let _ = std::fs::remove_dir_all(&dir);
	let store = ChunkStore::open(&dir).expect("open store");
	let base_image = synth_image(image_len);
	let mut chain = Chain::new();
	let base_start = Instant::now();
	chain.push(Snapshot::from_image(&store, 1024 * 1024, &base_image).expect("base")).expect("push");
	let base_secs = base_start.elapsed().as_secs_f64();
	let base_stored = store.disk_bytes().expect("bytes");

	let before = base_stored;
	let fork_start = Instant::now();
	for i in 0..32u64 {
		let mut fork = chain.tip().expect("tip").fork();
		fork.write_chunk(&store, 0, &noisy_variant(i, 1024 * 1024)).expect("write chunk");
		chain.push(fork).expect("push");
	}
	let fork_secs_total = fork_start.elapsed().as_secs_f64();
	let after = store.disk_bytes().expect("bytes");
	println!("base_chunk_and_store_s\t{base_secs:.3}");
	println!("base_stored_MiB\t{:.1}", base_stored as f64 / (1024.0 * 1024.0));
	println!("forks\t32");
	println!("fork_total_s\t{fork_secs_total:.3}");
	println!("fork_MiB_added_MiB\t{:.1}", (after - before) as f64 / (1024.0 * 1024.0));
	println!("baseline_fork_MiB_each\t{:.1}", image_len as f64 / (1024.0 * 1024.0));

	// Restore the tip and compare against a plain file copy of the same image.
	let restore_path = format!("{root}/restored.img");
	let start = Instant::now();
	let written = chain.materialize(&store, &restore_path).expect("materialize");
	let restore_secs = start.elapsed().as_secs_f64();
	let copy_path = format!("{root}/copied.img");
	let start = Instant::now();
	std::fs::write(&copy_path, &dedup_image).expect("copy");
	let copy_secs = start.elapsed().as_secs_f64();
	println!("restore_s\t{:.3}", restore_secs);
	println!("restore_MiB_per_s\t{:.0}", (written as f64 / (1024.0 * 1024.0)) / restore_secs);
	println!("baseline_whole_file_write_s\t{:.3}", copy_secs);
	println!("baseline_whole_file_write_MiB_per_s\t{:.0}", (image_len as f64 / (1024.0 * 1024.0)) / copy_secs);
	println!("restored_bytes\t{written}");
}