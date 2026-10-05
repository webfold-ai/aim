//! Term dictionary point lookup: tantivy FST (upstream, unmodified) against a hashtrinity Table
//! with exact key compare, and a std HashMap as a third arm.
//!
//! SYNTHETIC: the term universe is sampled from /usr/share/dict/words with a Zipf(1.0) weight,
//! which is a shape, not a corpus. No claim is made about real postings or real queries here; the
//! point of the measurement is only the lookup step of one exact-term query.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::time::Instant;

use hashtrinity::Table;
use tantivy::directory::FileSlice;
use tantivy::postings::TermInfo;
use tantivy::termdict::TermDictionary;
use tantivy::termdict::TermDictionaryBuilder;

fn zipf_index(len: usize, s: f64, count: usize, seed: u64) -> Vec<usize> {
	// Deterministic inverse-CDF sampler over 1/rank^s, with a 64-bit LCG. No external rng crate.
	let mut cdf = Vec::with_capacity(len);
	let mut acc = 0.0f64;
	for r in 0..len {
		acc += 1.0 / ((r + 1) as f64).powf(s);
		cdf.push(acc);
	}
	let total = acc;
	let mut state = seed;
	let mut out = Vec::with_capacity(count);
	for _ in 0..count {
		state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
		let u = ((state >> 11) as f64 / (1u64 << 53) as f64) * total;
		let mut lo = 0usize;
		let mut hi = len - 1;
		while lo < hi {
			let mid = (lo + hi) / 2;
			if cdf[mid] < u {
				lo = mid + 1;
			} else {
				hi = mid;
			}
		}
		out.push(lo);
	}
	out
}

fn rss_bytes() -> u64 {
	let s = fs::read_to_string("/proc/self/statm").unwrap_or_default();
	let pages: u64 = s.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
	pages * 4096
}

fn stats(mut v: Vec<f64>) -> (f64, f64, f64, f64) {
	v.sort_by(|a, b| a.partial_cmp(b).unwrap());
	let n = v.len();
	let mean = v.iter().sum::<f64>() / n as f64;
	let p = |q: f64| v[((n as f64 * q) as usize).min(n - 1)];
	(mean, p(0.5), p(0.99), v[0])
}

fn main() {
	let args: Vec<String> = std::env::args().collect();
	let n_terms: usize = args.get(1).map(|s| s.parse().unwrap()).unwrap_or(100_000);
	let n_queries: usize = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(200_000);
	let reps: usize = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(15);

	let words: Vec<String> = fs::read_to_string("/usr/share/dict/words")
		.unwrap_or_default()
		.lines()
		.filter(|w| w.len() >= 3 && w.bytes().all(|b| b.is_ascii_lowercase()))
		.map(str::to_string)
		.collect();
	assert!(words.len() > 1000, "word list too small");

	// Distinct terms, Zipf-skewed, then sorted (an FST builder requires sorted keys).
	let picked = zipf_index(words.len(), 1.0, n_terms * 3, 0x5eed);
	let mut set: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
	for i in picked {
		set.insert(words[i].as_str());
		if set.len() >= n_terms {
			break;
		}
	}
	let terms: Vec<&str> = set.into_iter().collect();
	let terms: Vec<&str> = terms.iter().copied().take(n_terms).collect();
	eprintln!("terms: {}", terms.len());

	// Queries: 100% hit, drawn Zipf-skewed like a real term-frequency distribution.
	let qidx = zipf_index(terms.len(), 1.0, n_queries, 0xc0ffee);
	let queries: Vec<&str> = qidx.iter().map(|i| terms[*i]).collect();

	// ── arm A: tantivy FST term dictionary, built and mmap-ed exactly as tantivy does ──────────
	// Inside the worktree, never /tmp.
	let path = "terms.fst".to_string();
	{
		let file = fs::File::create(&path).unwrap();
		let mut builder = TermDictionaryBuilder::create(std::io::BufWriter::new(file)).unwrap();
		for (i, t) in terms.iter().enumerate() {
			builder
				.insert(
					t.as_bytes(),
					&TermInfo {
						doc_freq: (i as u64 % 100_000) as u32 + 1,
						postings_range: (i as u64 * 128)..(i as u64 * 128 + 128),
						positions_range: (i as u64 * 512)..(i as u64 * 512 + 512),
					},
				)
				.unwrap();
		}
		builder.finish().unwrap();
	}
	let fst_bytes = fs::metadata(&path).unwrap().len();
	let build_a = Instant::now();
	let slice = FileSlice::open(&path).unwrap();
	let dict = TermDictionary::open(slice).unwrap();
	let build_a = build_a.elapsed();

	let mut a: Vec<f64> = Vec::with_capacity(reps);
	let mut sink = 0u64;
	for _ in 0..reps {
		let t0 = Instant::now();
		for q in &queries {
			if let Ok(Some(info)) = dict.get(q.as_bytes()) {
				sink += info.doc_freq as u64;
			}
		}
		a.push(t0.elapsed().as_secs_f64() / queries.len() as f64 * 1e9);
	}

	// ── arm B: hashtrinity Table, exact key kept and compared ─────────────────────────────────
	let before = rss_bytes();
	let build_b = Instant::now();
	let mut table: Table<&[u8], u64> = Table::with_capacity(terms.len());
	for (i, t) in terms.iter().enumerate() {
		table.put(t.as_bytes(), i as u64 + 1);
	}
	let build_b = build_b.elapsed();
	let rss_b = rss_bytes().saturating_sub(before);

	let mut b: Vec<f64> = Vec::with_capacity(reps);
	for _ in 0..reps {
		let t0 = Instant::now();
		for q in &queries {
			if let Some(v) = table.get(q.as_bytes()) {
				sink += *v;
			}
		}
		b.push(t0.elapsed().as_secs_f64() / queries.len() as f64 * 1e9);
	}

	// ── arm C: std HashMap, the same shape a hash term dictionary would take ──────────────────
	let build_c = Instant::now();
	let mut map: HashMap<&[u8], u64> = HashMap::with_capacity(terms.len());
	for (i, t) in terms.iter().enumerate() {
		map.insert(t.as_bytes(), i as u64 + 1);
	}
	let build_c = build_c.elapsed();
	let mut c: Vec<f64> = Vec::with_capacity(reps);
	for _ in 0..reps {
		let t0 = Instant::now();
		for q in &queries {
			if let Some(v) = map.get(q.as_bytes()) {
				sink += *v;
			}
		}
		c.push(t0.elapsed().as_secs_f64() / queries.len() as f64 * 1e9);
	}

	// Correctness control: every arm must return the same value for every query.
	let mut mismatch = 0usize;
	for q in &queries {
		let va = dict.get(q.as_bytes()).unwrap().map(|i| i.doc_freq as u64);
		let vb = table.get(q.as_bytes()).copied();
		let vc = map.get(q.as_bytes()).copied();
		if va != vb || vb != vc {
			mismatch += 1;
		}
	}

	let (am, ap50, ap99, amin) = stats(a);
	let (bm, bp50, bp99, bmin) = stats(b);
	let (cm, cp50, cp99, cmin) = stats(c);
	println!("terms={} queries={} reps={}", terms.len(), queries.len(), reps);
	println!("arm          build_ms  bytes/rss   mean_ns  p50_ns  p99_ns  min_ns");
	println!("tantivy-fst  {:>8.1}  {:>10}  {:>7.0}  {:>6.0}  {:>6.0}  {:>6.0}", build_a.as_secs_f64() * 1e3, fst_bytes, am, ap50, ap99, amin);
	println!("ht-table     {:>8.1}  {:>10}  {:>7.0}  {:>6.0}  {:>6.0}  {:>6.0}", build_b.as_secs_f64() * 1e3, rss_b, bm, bp50, bp99, bmin);
	println!("std-hashmap  {:>8.1}  {:>10}  {:>7.0}  {:>6.0}  {:>6.0}  {:>6.0}", build_c.as_secs_f64() * 1e3, 0, cm, cp50, cp99, cmin);
	println!("mismatches={} sink={}", mismatch, sink);
	fs::remove_file(&path).ok();
	let mut so = std::io::stdout();
	let _ = writeln!(so, "done");
}