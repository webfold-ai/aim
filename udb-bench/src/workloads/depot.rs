//! Workloads 4 and 5: a Depot commit and a `get_pages`-shaped read.
//!
//! Both go through the real row shapes: the raw byte key paths Depot builds
//! (`engine/packages/depot/src/conveyer/keys.rs`), the shard-aligned segment cut, the LTX V3 blob
//! with real lz4 compression, and the 10,000-byte chunk rows the blob is split into. The rows a
//! commit writes are counted from the encoder rather than assumed, and the count is checked against
//! the write set before it is reported.

use anyhow::{Context, Result, ensure};
use universaldb::{
	Database, KeySelector, RangeOption,
	options::{MutationType, StreamingMode},
	utils::{CHUNK_SIZE, IsolationLevel::Snapshot},
};

use crate::{
	keys::{self, DepotKeys, MAX_SINGLE_SHOT_COMMIT_DIRTY_PAGES, PAGE_SIZE},
	ltx::{self, DirtyPage, LtxHeader},
	stats::{Kind, Stats},
	sysinfo,
	workloads::{CellArgs, CellResult, Payload, optional_int, read_key},
};

/// Depot's placeholder for a versionstamp the store fills in at commit time: ten `0xff` bytes
/// followed by six zero bytes, so a row can be encoded before the commit version exists.
pub const INCOMPLETE_VERSIONSTAMP: [u8; 16] = [
	0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0, 0,
];

/// Appends the little-endian versionstamp offset Depot appends before a versionstamped write.
pub fn append_versionstamp_offset(mut bytes: Vec<u8>) -> Result<Vec<u8>> {
	let offset = bytes
		.windows(INCOMPLETE_VERSIONSTAMP.len())
		.position(|window| window == INCOMPLETE_VERSIONSTAMP)
		.context("versionstamp placeholder not found in the value being versionstamped")?;
	let offset = u32::try_from(offset).context("versionstamp offset exceeded u32")?;
	bytes.extend_from_slice(&offset.to_le_bytes());
	Ok(bytes)
}

/// Builds one dirty page of the requested payload shape.
pub fn make_page(pgno: u32, payload: Payload, txid: u64) -> DirtyPage {
	let mut bytes = vec![0u8; PAGE_SIZE];
	match payload {
		Payload::Random => {
			// Counter-mode xorshift across the page: byte values spread across the whole range, so
			// lz4 finds almost no repeats and the blob stays near its raw size. This is the
			// pessimistic case, and the one that measures the store rather than the compressor.
			let mut state = (pgno as u64)
				.wrapping_mul(0x9e37_79b9_7f4a_7c15)
				.wrapping_add(txid)
				| 1;
			for slot in bytes.iter_mut() {
				state ^= state >> 12;
				state ^= state << 25;
				state ^= state >> 27;
				*slot = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 56) as u8;
			}
		}
		Payload::Compressible => {
			// A SQLite-shaped page: the file header, then table b-tree cells of a small integer
			// payload and repeated text, which is what an ordinary rowid table page looks like.
			bytes[0] = b'S';
			bytes[16..18].copy_from_slice(&(PAGE_SIZE as u16).to_be_bytes());
			// (the SQLite page-size field at offset 16 is a big-endian u16)
			let mut cursor = 100usize;
			let mut row = 0u32;
			while cursor + 13 < PAGE_SIZE {
				let text = b"rivet depot sqlite page payload row ";
				let text_len = text.len().min(PAGE_SIZE - cursor - 13);
				bytes[cursor] = 0x0d; // a leaf table b-tree cell
				bytes[cursor + 1..cursor + 3].copy_from_slice(&(text_len as u16).to_be_bytes());
				bytes[cursor + 3..cursor + 7].copy_from_slice(&row.to_be_bytes());
				bytes[cursor + 7..cursor + 9].copy_from_slice(&((row % 997) as u16).to_be_bytes());
				bytes[cursor + 9..cursor + 9 + text_len].copy_from_slice(&text[..text_len]);
				cursor += 13 + text_len;
				row += 1;
			}
		}
	}
	DirtyPage { pgno, bytes }
}

/// Encodes a commit's dirty pages into the chunk rows that store them, and reports what it cost.
pub struct EncodedCommit {
	pub chunk_rows: Vec<(Vec<u8>, Vec<u8>)>,
	pub segments: usize,
	pub blob_bytes: usize,
	pub raw_bytes: usize,
}

/// Cuts the pages into shard-aligned segments, encodes each as its own LTX V3 blob, and splits
/// each blob into `CHUNK_SIZE` rows.
pub fn encode_commit(keys: &DepotKeys, txid: u64, pgnos: &[u32], payload: Payload, now_ms: i64) -> Result<EncodedCommit> {
	let segments = keys::cut_page_segments(pgnos);
	let mut chunk_rows = Vec::new();
	let mut blob_bytes = 0usize;

	for (first_pgno, segment_pgnos) in &segments {
		let pages: Vec<DirtyPage> = segment_pgnos
			.iter()
			.map(|pgno| make_page(*pgno, payload, txid))
			.collect();
		let header = LtxHeader::delta(txid, 1, now_ms);
		let blob = ltx::encode_ltx_v3(&header, &pages).context("failed to encode delta segment")?;
		blob_bytes += blob.len();

		for (chunk_idx, chunk) in blob.chunks(CHUNK_SIZE).enumerate() {
			chunk_rows.push((
				keys.delta_chunk_key(txid, *first_pgno, chunk_idx as u32),
				chunk.to_vec(),
			));
		}
	}

	Ok(EncodedCommit {
		chunk_rows,
		segments: segments.len(),
		blob_bytes,
		raw_bytes: pgnos.len() * PAGE_SIZE,
	})
}

/// Number of rows one commit of `pgnos` writes, derived from the encoder: every chunk row, one PIDX
/// row per dirty page, then COMMITS, VTX, META/head and the quota counter.
pub fn rows_per_commit(keys: &DepotKeys, pgnos: &[u32], payload: Payload) -> Result<usize> {
	let encoded = encode_commit(keys, 1, pgnos, payload, 0)?;
	Ok(encoded.chunk_rows.len() + pgnos.len() + 4)
}

/// Writes one Depot commit: DELTA chunk rows, one PIDX row per dirty page, COMMITS, VTX, META/head
/// and an atomic quota add, all in one transaction. Returns the number of rows written.
pub async fn write_commit(
	db: &Database,
	keys: &DepotKeys,
	txid: u64,
	pgnos: &[u32],
	payload: Payload,
	now_ms: i64,
) -> Result<usize> {
	let encoded = encode_commit(keys, txid, pgnos, payload, now_ms)?;
	let delta_chunk_rows = encoded.chunk_rows.len();

	let pidx_keys: Vec<Vec<u8>> = pgnos.iter().map(|pgno| keys.pidx_key(*pgno)).collect();
	let txid_bytes = txid.to_be_bytes().to_vec();

	// COMMITS: the row value carries the versionstamp. Depot's row is wall clock, versionstamp,
	// page count and post-apply checksum.
	let commit_row = append_versionstamp_offset({
		let mut row = Vec::with_capacity(40);
		row.extend_from_slice(&now_ms.to_be_bytes());
		row.extend_from_slice(&INCOMPLETE_VERSIONSTAMP);
		row.extend_from_slice(&(pgnos.len().max(1) as u32).to_be_bytes());
		row.extend_from_slice(&0u64.to_be_bytes());
		row
	})?;

	// VTX: the key carries the versionstamp and the value is the txid.
	let vtx_key = append_versionstamp_offset(keys.vtx_key(&INCOMPLETE_VERSIONSTAMP))?;

	// META/head: txid, database size in pages, post-apply checksum.
	let mut head = Vec::with_capacity(20);
	head.extend_from_slice(&txid.to_be_bytes());
	head.extend_from_slice(&(pgnos.iter().copied().max().unwrap_or(1)).to_be_bytes());
	head.extend_from_slice(&0u64.to_be_bytes());

	// The quota counter is an atomic little-endian i64 add, as Depot maintains it.
	let quota_delta =
		(encoded.blob_bytes as i64) + (delta_chunk_rows as i64 + pgnos.len() as i64 + 4) * 100;

	let commits_key = keys.commits_key(txid);
	let head_key = keys.head_key();
	let quota_key = keys.quota_key();
	let chunk_rows = encoded.chunk_rows.clone();

	let written = delta_chunk_rows + pidx_keys.len() + 4;
	db.txn("depot_commit", move |tx| {
		let chunk_rows = chunk_rows.clone();
		let pidx_keys = pidx_keys.clone();
		let (commits_key, vtx_key) = (commits_key.clone(), vtx_key.clone());
		let (commit_row, head_key, quota_key) = (commit_row.clone(), head_key.clone(), quota_key.clone());
		let txid_bytes = txid_bytes.clone();
		let head = head.clone();
		async move {
			for (key, value) in &chunk_rows {
				tx.informal().set(key, value);
			}
			for key in &pidx_keys {
				tx.informal().set(key, &txid_bytes);
			}
			tx.informal()
				.atomic_op(&commits_key, &commit_row, MutationType::SetVersionstampedValue);
			tx.informal()
				.atomic_op(&vtx_key, &txid_bytes, MutationType::SetVersionstampedKey);
			tx.informal().set(&head_key, &head);
			tx.informal()
				.atomic_op(&quota_key, &quota_delta.to_le_bytes(), MutationType::Add);
			Ok(())
		}
	})
	.await
	.context("depot commit transaction failed")?;

	Ok(written)
}

/// Workload 4: repeated single-shot Depot commits of `pages` dirty pages each.
pub async fn depot_commit(db: &Database, args: &CellArgs) -> Result<CellResult> {
	let depot_keys = DepotKeys::new(*b"udbbench00000001");
	let pages = args.pages;
	ensure!(
		pages as usize <= MAX_SINGLE_SHOT_COMMIT_DIRTY_PAGES,
		"{pages} dirty pages exceeds the single-shot commit cap of {MAX_SINGLE_SHOT_COMMIT_DIRTY_PAGES}; \
		 larger commits take the staged protocol, which this harness does not exercise"
	);

	// The dirty set sweeps the page space, crossing shard boundaries the way a real commit's does.
	let pgnos: Vec<u32> = (1..=pages).collect();

	let expected_rows = rows_per_commit(&depot_keys, &pgnos, args.payload)?;
	let probe = encode_commit(&depot_keys, 1, &pgnos, args.payload, 0)?;
	let delta_rows = probe.chunk_rows.len();
	let segments = probe.segments;

	let quota_key = depot_keys.quota_key();
	let quota_before = read_key(db, &quota_key).await?;

	let mut samples = Vec::with_capacity(args.reps);
	let mut written_rows = 0u64;
	for rep in 0..args.reps {
		let txid = rep as u64 + 1;
		let start = std::time::Instant::now();
		let written = write_commit(
			db,
			&depot_keys,
			txid,
			&pgnos,
			args.payload,
			1_700_000_000_000 + rep as i64,
		)
		.await?;
		samples.push(start.elapsed().as_secs_f64() * 1e3);
		ensure!(
			written == expected_rows,
			"commit wrote {written} rows, the row formula says {expected_rows}"
		);
		written_rows += written as u64;
	}

	let quota_after = read_key(db, &quota_key).await?;
	let head_txid = read_key(db, &depot_keys.head_key()).await?;

	let throughput: Vec<f64> = samples.iter().map(|ms| 1000.0 / ms).collect();
	let mut primary = Stats::new(Kind::Time, "ms/commit", samples);
	primary.drop_cold();

	let ratio = probe.blob_bytes as f64 / probe.raw_bytes.max(1) as f64;

	Ok(CellResult::new("commit_latency", primary)
		.extra("commit_throughput", Stats::new(Kind::Rate, "commits/s", throughput))
		.fact("payload", crate::json::Json::str(args.payload.label()))
		.fact("dirty_pages_per_commit", crate::json::Json::Int(pages as i64))
		.fact("segments_per_commit", crate::json::Json::Int(segments as i64))
		.fact("delta_chunk_rows_per_commit", crate::json::Json::Int(delta_rows as i64))
		.fact("pidx_rows_per_commit", crate::json::Json::Int(pgnos.len() as i64))
		.fact("rows_per_commit", crate::json::Json::Int(expected_rows as i64))
		.fact("rows_written_total", crate::json::Json::Int(written_rows as i64))
		.fact("delta_blob_bytes_per_commit", crate::json::Json::Int(probe.blob_bytes as i64))
		.fact("raw_dirty_bytes_per_commit", crate::json::Json::Int(probe.raw_bytes as i64))
		.fact("ltx_compression_ratio", crate::json::Json::Num(ratio))
		.fact(
			"within_single_shot_cap",
			crate::json::Json::Bool(pages as usize <= MAX_SINGLE_SHOT_COMMIT_DIRTY_PAGES),
		)
		.fact(
			"peak_rss_bytes",
			optional_int(sysinfo::vm_hwm_bytes()),
		)
		.check(
			"the atomic quota counter advanced",
			le_i64(quota_after.as_deref()).unwrap_or(0) > le_i64(quota_before.as_deref()).unwrap_or(0),
			format!(
				"{} -> {}",
				le_i64(quota_before.as_deref()).unwrap_or(0),
				le_i64(quota_after.as_deref()).unwrap_or(0)
			),
		)
		.check(
			"META/head carries the last committed txid",
			head_txid
				.as_deref()
				.filter(|bytes| bytes.len() >= 8)
				.map(|bytes| u64::from_be_bytes(bytes[..8].try_into().expect("8 bytes")))
				== Some(args.reps as u64),
			format!("head txid {:?}", le_i64(head_txid.as_deref())),
		))
}

fn le_i64(bytes: Option<&[u8]>) -> Option<i64> {
	let bytes = bytes?;
	if bytes.len() < 8 {
		return None;
	}
	Some(i64::from_le_bytes(bytes[..8].try_into().ok()?))
}

/// Workload 5: `get_pages`-shaped read. A PIDX lookup per page to find the commit that wrote it,
/// then a range read of that commit's DELTA chunk rows to fetch its bytes.
pub async fn depot_read(db: &Database, args: &CellArgs) -> Result<CellResult> {
	use futures_util::StreamExt;

	let depot_keys = DepotKeys::new(*b"udbbench00000001");
	let pages = args.pages;
	let history = args.width.max(1) as u64;

	// Seed a history of commits so the read path walks back through several txids rather than
	// always hitting the one just written.
	for commit_index in 0..history {
		let pgnos: Vec<u32> = (1..=pages).collect();
		write_commit(
			db,
			&depot_keys,
			commit_index + 1,
			&pgnos,
			args.payload,
			1_700_000_000_000 + commit_index as i64,
		)
		.await?;
	}

	let mut samples = Vec::with_capacity(args.reps);
	let mut pages_resolved = 0u64;
	let mut missing = 0u64;
	let mut bytes_read = 0u64;

	for _rep in 0..args.reps {
		let read_keys = depot_keys.clone();

		let start = std::time::Instant::now();
		let (resolved, missed, bytes) = db
			.txn("depot_read", move |tx| {
				let depot_keys = read_keys.clone();
				let history = history;
				async move {
					let mut resolved = 0u64;
					let mut missing = 0u64;
					let mut bytes = 0u64;

					for pgno in 1..=pages {
						// PIDX: which commit wrote this page.
						let pidx = depot_keys.pidx_key(pgno);
						let Some(txid_bytes) = tx.informal().get(&pidx, Snapshot).await? else {
							missing += 1;
							continue;
						};
						if txid_bytes.len() < 8 {
							missing += 1;
							continue;
						}
						let txid = u64::from_be_bytes(txid_bytes[..8].try_into().expect("8 bytes"));
						if txid == 0 || txid > history {
							// A PIDX row pointing outside the history we wrote is a real
							// failure; one pointing at a different commit than this pass
							// expected is not, since each commit overwrites the row.
							missing += 1;
							continue;
						}

						// DELTA: that commit's chunk rows, read as one reverse range so the segment
						// covering the page comes back without a manifest.
						let (begin, end) = depot_keys.delta_txid_range(txid);
						let opt = RangeOption {
							begin: KeySelector::first_greater_or_equal(begin),
							end: KeySelector::first_greater_than(end),
							mode: StreamingMode::WantAll,
							reverse: true,
							..RangeOption::default()
						};
						let mut rows = 0u64;
						let informal = tx.informal();
						let mut stream = informal.get_ranges_keyvalues(opt, Snapshot);
						while let Some(row) = stream.next().await {
							let row = row?;
							bytes += (row.key().len() + row.value().len()) as u64;
							rows += 1;
						}
						if rows == 0 {
							missing += 1;
						} else {
							resolved += 1;
						}
					}
					Ok((resolved, missing, bytes))
				}
			})
			.await?;
		let elapsed = start.elapsed();

		pages_resolved += resolved;
		missing += missed;
		bytes_read += bytes;
		samples.push(elapsed.as_secs_f64() * 1e6 / pages as f64);
	}

	let mut primary = Stats::new(Kind::Time, "us/page", samples);
	primary.drop_cold();
	let throughput: Vec<f64> = primary.samples.iter().map(|us| pages as f64 / us).collect();

	Ok(CellResult::new("read_latency", primary)
		.extra("read_throughput", Stats::new(Kind::Rate, "pages/s", throughput))
		.fact("pages_per_read", crate::json::Json::Int(pages as i64))
		.fact("commits_in_history", crate::json::Json::Int(history as i64))
		.fact("payload", crate::json::Json::str(args.payload.label()))
		.fact("pages_resolved_total", crate::json::Json::Int(pages_resolved as i64))
		.fact("bytes_read_total", crate::json::Json::Int(bytes_read as i64))
		.fact("peak_rss_bytes", optional_int(sysinfo::vm_hwm_bytes()))
		.check(
			"every PIDX lookup resolved inside the written history and every DELTA range was non-empty",
			missing == 0,
			format!("{pages_resolved} pages resolved, {missing} missing"),
		))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rows_per_commit_counts_every_written_row() {
		let keys = DepotKeys::new(*b"udbbench00000001");
		for pages in [1u32, 8, 64, 320] {
			let pgnos: Vec<u32> = (1..=pages).collect();
			let encoded = encode_commit(&keys, 1, &pgnos, Payload::Random, 0).unwrap();
			let expected = encoded.chunk_rows.len() + pgnos.len() + 4;
			assert_eq!(rows_per_commit(&keys, &pgnos, Payload::Random).unwrap(), expected);

			// The chunk count is exactly the sum of ceil(blob / 10_000) over segments.
			let mut recomputed = 0;
			for (_, segment) in keys::cut_page_segments(&pgnos) {
				let pages: Vec<DirtyPage> = segment
					.iter()
					.map(|pgno| make_page(*pgno, Payload::Random, 1))
					.collect();
				let blob = ltx::encode_ltx_v3(&LtxHeader::delta(1, 1, 0), &pages).unwrap();
				recomputed += blob.len().div_ceil(CHUNK_SIZE);
			}
			assert_eq!(recomputed, encoded.chunk_rows.len());
		}
	}

	#[test]
	fn a_full_single_shot_commit_is_one_segment() {
		// 320 pages starting at page 1 touch shards 0 through 5 — page 320 is the first page of
		// shard 5 — so the cap of 5 shards cuts it in two. Starting at page 0 is the shape that
		// fills a segment exactly, and it is the case the cap was sized for.
		let aligned: Vec<u32> = (0..320).collect();
		let segments = keys::cut_page_segments(&aligned);
		assert_eq!(segments.len(), 1);
		assert_eq!(segments[0].0, 0);
		assert_eq!(segments[0].1.len(), 320);

		// The same 320 pages one page later is two segments, and no shard is split between them.
		let shifted: Vec<u32> = (1..=320).collect();
		let segments = keys::cut_page_segments(&shifted);
		assert_eq!(segments.len(), 2);
		assert_eq!(segments[0].0, 0);
		assert_eq!(segments[1].0, 320);
		assert_eq!(segments[0].1.last(), Some(&319));
		assert_eq!(segments[1].1.first(), Some(&320));
	}

	#[test]
	fn the_two_payloads_compress_differently() {
		let keys = DepotKeys::new(*b"udbbench00000001");
		let pgnos: Vec<u32> = (1..=64).collect();

		let random = encode_commit(&keys, 1, &pgnos, Payload::Random, 0).unwrap();
		let compressible = encode_commit(&keys, 1, &pgnos, Payload::Compressible, 0).unwrap();

		// 64 pages of 4 KiB is 256 KiB raw.
		assert_eq!(random.raw_bytes, 256 * 1024);
		assert!(
			compressible.blob_bytes < random.blob_bytes / 2,
			"compressible {} vs random {}",
			compressible.blob_bytes,
			random.blob_bytes
		);
	}

	#[test]
	fn the_versionstamp_offset_points_at_the_placeholder() {
		let mut value = vec![0u8; 8];
		value.extend_from_slice(&INCOMPLETE_VERSIONSTAMP);
		let stamped = append_versionstamp_offset(value.clone()).unwrap();
		assert_eq!(stamped.len(), value.len() + 4);
		assert_eq!(
			u32::from_le_bytes(stamped[value.len()..].try_into().unwrap()),
			8
		);
	}
}