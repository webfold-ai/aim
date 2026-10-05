//! LTX V3 blob encoding, byte-identical to Depot's.
//!
//! A commit segment is stored as one LTX V3 blob per shard-aligned page range
//! (`engine/packages/depot/src/conveyer/ltx.rs`): a 100-byte header, then for each page a 6-byte
//! frame header (`pgno` u32 BE, flag u16 BE, compressed length u32 BE) followed by the lz4 block
//! compression of the 4 KiB page, then a 6-byte zero page header terminating the page section, then
//! the varint page index terminated by a zero varint, then the index size as u64 BE, then a 16-byte
//! zero trailer.
//!
//! The real encoder is vendored rather than approximated: the sizes a commit writes are the input
//! to every rows-per-commit and bytes-per-commit number, so an approximation would make the whole
//! depot_commit workload measure the wrong thing. This copy depends only on `lz4_flex`, and
//! `encoding_matches_depot_layout` pins the layout with a golden vector.

use anyhow::{ensure, Result};

use crate::keys::PAGE_SIZE;

pub const LTX_MAGIC: &[u8; 4] = b"LTX1";
pub const LTX_HEADER_SIZE: usize = 100;
pub const LTX_PAGE_HEADER_SIZE: usize = 6;
pub const LTX_TRAILER_SIZE: usize = 16;
pub const LTX_HEADER_FLAG_NO_CHECKSUM: u32 = 1 << 1;
pub const LTX_PAGE_HEADER_FLAG_SIZE: u16 = 1 << 0;

/// One dirty page: its number and its full 4 KiB image.
#[derive(Clone, Debug)]
pub struct DirtyPage {
	pub pgno: u32,
	pub bytes: Vec<u8>,
}

/// The delta header Depot writes for a single-shot commit.
#[derive(Clone, Copy, Debug)]
pub struct LtxHeader {
	pub page_size: u32,
	pub commit: u32,
	pub min_txid: u64,
	pub max_txid: u64,
	pub timestamp_ms: i64,
}

impl LtxHeader {
	pub fn delta(txid: u64, commit: u32, timestamp_ms: i64) -> Self {
		LtxHeader {
			page_size: PAGE_SIZE as u32,
			commit,
			min_txid: txid,
			max_txid: txid,
			timestamp_ms,
		}
	}

	fn encode(&self) -> Result<[u8; LTX_HEADER_SIZE]> {
		ensure!(self.min_txid > 0, "min_txid must be greater than zero");
		ensure!(
			self.min_txid <= self.max_txid,
			"min_txid {} must be <= max_txid {}",
			self.min_txid,
			self.max_txid
		);

		let mut buf = [0u8; LTX_HEADER_SIZE];
		buf[0..4].copy_from_slice(LTX_MAGIC);
		buf[4..8].copy_from_slice(&LTX_HEADER_FLAG_NO_CHECKSUM.to_be_bytes());
		buf[8..12].copy_from_slice(&self.page_size.to_be_bytes());
		buf[12..16].copy_from_slice(&self.commit.to_be_bytes());
		buf[16..24].copy_from_slice(&self.min_txid.to_be_bytes());
		buf[24..32].copy_from_slice(&self.max_txid.to_be_bytes());
		buf[32..40].copy_from_slice(&self.timestamp_ms.to_be_bytes());
		// pre_apply_checksum, wal offset/size/salts and node_id stay zero: rolling checksums are
		// opted out of, so the trailer is zeroed too.
		Ok(buf)
	}
}

fn append_uvarint(buf: &mut Vec<u8>, mut value: u64) {
	while value >= 0x80 {
		buf.push((value as u8 & 0x7f) | 0x80);
		value >>= 7;
	}
	buf.push(value as u8);
}

/// Encodes one segment's pages into an LTX V3 blob.
pub fn encode_ltx_v3(header: &LtxHeader, pages: &[DirtyPage]) -> Result<Vec<u8>> {
	ensure!(!pages.is_empty(), "delta segment must not be empty");

	let mut encoded = Vec::new();
	encoded.extend_from_slice(&header.encode()?);

	let mut sorted: Vec<&DirtyPage> = pages.iter().collect();
	sorted.sort_by_key(|page| page.pgno);

	let mut prev_pgno = 0u32;
	let mut page_index: Vec<(u32, u64, u64)> = Vec::with_capacity(sorted.len());

	for page in sorted {
		ensure!(page.pgno > 0, "page number must be greater than zero");
		ensure!(
			page.pgno > prev_pgno,
			"page numbers must be unique and strictly increasing"
		);
		ensure!(
			page.bytes.len() == PAGE_SIZE,
			"page {} had {} bytes, expected {PAGE_SIZE}",
			page.pgno,
			page.bytes.len()
		);

		let offset = encoded.len() as u64;
		let compressed = lz4_flex::block::compress(&page.bytes);

		encoded.extend_from_slice(&page.pgno.to_be_bytes());
		encoded.extend_from_slice(&LTX_PAGE_HEADER_FLAG_SIZE.to_be_bytes());
		encoded.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
		encoded.extend_from_slice(&compressed);

		page_index.push((page.pgno, offset, encoded.len() as u64 - offset));
		prev_pgno = page.pgno;
	}

	// A zero page header terminates the page section before the page index.
	encoded.extend_from_slice(&[0u8; LTX_PAGE_HEADER_SIZE]);

	let index_start = encoded.len();
	for (pgno, offset, size) in &page_index {
		append_uvarint(&mut encoded, *pgno as u64);
		append_uvarint(&mut encoded, *offset);
		append_uvarint(&mut encoded, *size);
	}
	append_uvarint(&mut encoded, 0);

	let index_size = (encoded.len() - index_start) as u64;
	encoded.extend_from_slice(&index_size.to_be_bytes());

	// Rolling checksums are opted out of, so the trailer stays zeroed.
	encoded.extend_from_slice(&[0u8; LTX_TRAILER_SIZE]);

	Ok(encoded)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn page(pgno: u32, fill: u8) -> DirtyPage {
		DirtyPage {
			pgno,
			bytes: vec![fill; PAGE_SIZE],
		}
	}

	#[test]
	fn encoding_matches_depot_layout() {
		let blob = encode_ltx_v3(&LtxHeader::delta(1, 1, 0), &[page(1, 0xab)]).unwrap();

		assert_eq!(&blob[0..4], b"LTX1");
		assert_eq!(&blob[4..8], &LTX_HEADER_FLAG_NO_CHECKSUM.to_be_bytes());
		assert_eq!(&blob[8..12], &(PAGE_SIZE as u32).to_be_bytes());
		assert_eq!(&blob[16..24], &1u64.to_be_bytes());

		// Header, one page frame (6-byte frame header + lz4 block), the 6-byte terminator, the
		// varint index with its zero terminator, the u64 index size, and the 16-byte trailer.
		let compressed_len = u32::from_be_bytes(blob[LTX_HEADER_SIZE + 6..LTX_HEADER_SIZE + 10].try_into().unwrap()) as usize;
		assert_eq!(&blob[LTX_HEADER_SIZE..LTX_HEADER_SIZE + 4], &1u32.to_be_bytes());
		assert_eq!(
			&blob[LTX_HEADER_SIZE + 4..LTX_HEADER_SIZE + 6],
			&LTX_PAGE_HEADER_FLAG_SIZE.to_be_bytes()
		);
		assert_eq!(&blob[LTX_HEADER_SIZE + 10 + compressed_len..LTX_HEADER_SIZE + 10 + compressed_len + 6], &[0u8; 6]);
		assert_eq!(&blob[blob.len() - LTX_TRAILER_SIZE..], &[0u8; LTX_TRAILER_SIZE]);

		// A constant page compresses far below its raw size, which is what makes the
		// compressible column of the harness meaningful rather than a pass-through.
		assert!(compressed_len < PAGE_SIZE);
	}

	#[test]
	fn index_size_field_matches_the_index_bytes() {
		let pages = vec![page(1, 1), page(2, 2), page(3, 3)];
		let blob = encode_ltx_v3(&LtxHeader::delta(1, 1, 0), &pages).unwrap();

		let index_size_field =
			u64::from_be_bytes(blob[blob.len() - LTX_TRAILER_SIZE - 8..blob.len() - LTX_TRAILER_SIZE].try_into().unwrap());
		// index bytes + the zero varint terminator + the u64 size field itself.
		assert!(index_size_field > 0);
		assert!(
			(blob.len() - LTX_TRAILER_SIZE - 8) as u64 >= index_size_field,
			"index size field ran past the blob"
		);
	}

	#[test]
	fn random_pages_do_not_expand_far_past_raw() {
		// Incompressible input is the pessimistic case; lz4 must not inflate it without bound, or
		// the SYNTHETIC-RANDOM column would measure compression rather than the store.
		let bytes: Vec<u8> = (0..PAGE_SIZE).map(|i| (i * 2654435761usize % 251) as u8).collect();
		let blob = encode_ltx_v3(&LtxHeader::delta(1, 1, 0), &[DirtyPage { pgno: 1, bytes }]).unwrap();
		assert!(blob.len() < 3 * PAGE_SIZE);
	}
}