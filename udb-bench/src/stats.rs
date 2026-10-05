//! Observation statistics.
//!
//! Reported as mean / sd / min / median / p95 / p99 / n over the observations of one cell, so a
//! reader can see the spread rather than only the average. Percentiles use the nearest-rank method
//! on the sorted sample, which needs no interpolation assumption and never invents a value that was
//! not observed.

use crate::json::Json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
	/// A duration; larger is worse.
	Time,
	/// A rate; larger is better.
	Rate,
}

impl Kind {
	pub fn as_str(self) -> &'static str {
		match self {
			Kind::Time => "time",
			Kind::Rate => "rate",
		}
	}
}

#[derive(Clone, Debug)]
pub struct Stats {
	pub kind: Kind,
	pub unit: String,
	pub samples: Vec<f64>,
}

impl Stats {
	pub fn new(kind: Kind, unit: impl Into<String>, samples: Vec<f64>) -> Self {
		Stats {
			kind,
			unit: unit.into(),
			samples,
		}
	}

	fn sorted(&self) -> Vec<f64> {
		let mut sorted = self.samples.clone();
		sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
		sorted
	}

	pub fn n(&self) -> usize {
		self.samples.len()
	}

	pub fn mean(&self) -> Option<f64> {
		if self.samples.is_empty() {
			return None;
		}
		Some(self.samples.iter().sum::<f64>() / self.samples.len() as f64)
	}

	pub fn stddev(&self) -> Option<f64> {
		let mean = self.mean()?;
		if self.samples.len() < 2 {
			return Some(0.0);
		}
		let variance = self
			.samples
			.iter()
			.map(|sample| (sample - mean).powi(2))
			.sum::<f64>()
			/ (self.samples.len() as f64 - 1.0);
		Some(variance.sqrt())
	}

	pub fn min(&self) -> Option<f64> {
		self.sorted().first().copied()
	}

	pub fn max(&self) -> Option<f64> {
		self.sorted().last().copied()
	}

	/// Nearest-rank percentile: the smallest observed value at or above the requested rank.
	pub fn percentile(&self, p: f64) -> Option<f64> {
		let sorted = self.sorted();
		if sorted.is_empty() {
			return None;
		}
		let rank = (p * sorted.len() as f64).ceil() as usize;
		let idx = rank.saturating_sub(1).min(sorted.len() - 1);
		Some(sorted[idx])
	}

	pub fn median(&self) -> Option<f64> {
		self.percentile(0.5)
	}

	/// Drop the first observation of each cell from the reported statistics.
	///
	/// The first pass over a dataset is the cold pass: the page cache is empty and the read path is
	/// unexercised. Reporting it inside the mean would make every cell depend on how cold the box
	/// happened to be, so it is kept separately as the cold observation and the hot statistics are
	/// computed over what follows.
	pub fn drop_cold(&mut self) {
		if !self.samples.is_empty() {
			self.samples.remove(0);
		}
	}

	pub fn to_json(&self) -> Json {
		let num = |value: Option<f64>| match value {
			Some(value) => Json::Num(value),
			None => Json::Null,
		};
		Json::Obj(vec![
			("kind".into(), Json::str(self.kind.as_str())),
			("unit".into(), Json::str(self.unit.clone())),
			("min".into(), num(self.min())),
			("mean".into(), num(self.mean())),
			("median".into(), num(self.median())),
			("p95".into(), num(self.percentile(0.95))),
			("p99".into(), num(self.percentile(0.99))),
			("max".into(), num(self.max())),
			("stddev".into(), num(self.stddev())),
			("n".into(), Json::Int(self.n() as i64)),
			// The observations themselves, so a later pass can pool the launches of one cell
			// rather than averaging their averages.
			(
				"samples".into(),
				Json::Arr(self.samples.iter().copied().map(Json::Num).collect()),
			),
		])
	}
}