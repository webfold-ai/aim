//! REG-4 reservoir baseline: random Fourier features over hashed-trigram
//! counts, closed-form one-vs-rest ridge.
//!
//! "Reservoir" is the floor. If a smarter architecture can't beat this
//! on the same held-out split, the architecture is drag — same rule as
//! `memoryfold`'s internal `REG-4`.

use crate::features::fnv1a32;
use rand::{Rng, SeedableRng};
use rand_distr::{Distribution, Normal};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Number of trigram buckets.
pub const N_BUCKETS: usize = 1 << 16;

/// Output feature dimension.
pub const N_FEATURES: usize = 1024;

/// Ridge regularization.
pub const LAMBDA: f64 = 1.0;

/// One-vs-rest ridge regression over hashed-trigram random Fourier features.
#[derive(Debug, Serialize, Deserialize)]
pub struct Reservoir {
    pub projection: Vec<f64>,
    pub bias: Vec<f64>,
    pub weights: Vec<Vec<f64>>,
    pub class_labels: Vec<String>,
    pub seed: u64,
}

impl Reservoir {
    pub fn train(rows: &[crate::schema::Row], seed: u64) -> Self {
        let mut vocab: Vec<String> = Vec::new();
        let mut label_to_idx: HashMap<String, usize> = HashMap::new();
        for r in rows {
            for lab in &r.labels {
                if !label_to_idx.contains_key(lab) {
                    label_to_idx.insert(lab.clone(), vocab.len());
                    vocab.push(lab.clone());
                }
            }
        }
        if vocab.is_empty() {
            vocab.push("__none__".to_string());
        }
        let n_classes = vocab.len();

        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let normal = Normal::new(0.0, 1.0 / (N_BUCKETS as f64).sqrt()).unwrap();
        let mut projection = Vec::with_capacity(N_BUCKETS * N_FEATURES);
        for _ in 0..(N_BUCKETS * N_FEATURES) {
            projection.push(normal.sample(&mut rng));
        }
        let bias: Vec<f64> = (0..N_FEATURES)
            .map(|_| rng.gen_range(0.0..(2.0 * std::f64::consts::PI)))
            .collect();

        let mut features = Vec::with_capacity(rows.len());
        let mut targets = vec![vec![0.0_f64; n_classes]; rows.len()];
        for (i, r) in rows.iter().enumerate() {
            features.push(featurize(&r.text, &projection, &bias));
            if let Some(c) = r.class {
                if (c as usize) < n_classes {
                    targets[i][c as usize] = 1.0;
                }
            } else {
                for lab in &r.labels {
                    if let Some(&idx) = label_to_idx.get(lab) {
                        targets[i][idx] = 1.0;
                    }
                }
            }
        }

        let mut weights = vec![vec![0.0_f64; N_FEATURES]; n_classes];
        for c in 0..n_classes {
            let y_c: Vec<f64> = targets.iter().map(|t| t[c]).collect();
            weights[c] = solve_ridge(&features, &y_c, LAMBDA);
        }

        Reservoir {
            projection,
            bias,
            weights,
            class_labels: vocab,
            seed,
        }
    }

    pub fn predict(&self, text: &str) -> (usize, Vec<String>, f64) {
        let f = featurize(text, &self.projection, &self.bias);
        let mut best_class = 0usize;
        let mut best_score = f64::NEG_INFINITY;
        for (c, w) in self.weights.iter().enumerate() {
            let s = dot(&f, w);
            if s > best_score {
                best_score = s;
                best_class = c;
            }
        }
        let labels = vec![self
            .class_labels
            .get(best_class)
            .cloned()
            .unwrap_or_else(|| "__none__".to_string())];
        let max_s = best_score;
        let exps: Vec<f64> = self
            .weights
            .iter()
            .map(|w| (dot(&f, w) - max_s).exp())
            .collect();
        let sum: f64 = exps.iter().sum();
        let confidence = if sum == 0.0 { 0.0 } else { exps[best_class] / sum };
        (best_class, labels, confidence)
    }

    pub fn n_classes(&self) -> usize {
        self.class_labels.len()
    }
}

fn featurize(text: &str, projection: &[f64], bias: &[f64]) -> Vec<f64> {
    let bytes = text.as_bytes();
    let mut counts = vec![0.0_f64; N_BUCKETS];
    if bytes.len() >= 3 {
        for w in bytes.windows(3) {
            let h = fnv1a32(w);
            counts[(h as usize) & (N_BUCKETS - 1)] += 1.0;
        }
    } else if !bytes.is_empty() {
        for &b in bytes {
            let h = fnv1a32(&[b]);
            counts[(h as usize) & (N_BUCKETS - 1)] += 1.0;
        }
    }

    let mut out = vec![0.0_f64; N_FEATURES];
    for j in 0..N_FEATURES {
        let mut acc = bias[j];
        for k in 0..N_BUCKETS {
            if counts[k] != 0.0 {
                acc += counts[k] * projection[k * N_FEATURES + j];
            }
        }
        out[j] = acc.cos();
    }
    out
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    debug_assert_eq!(a.len(), b.len());
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn solve_ridge(features: &[Vec<f64>], targets: &[f64], lambda: f64) -> Vec<f64> {
    let n = features.first().map(|f| f.len()).unwrap_or(0);
    if n == 0 {
        return Vec::new();
    }

    let mut xtx = vec![vec![0.0_f64; n]; n];
    let mut xty = vec![0.0_f64; n];
    for (row, &t) in features.iter().zip(targets.iter()) {
        for i in 0..n {
            xty[i] += row[i] * t;
            for j in 0..n {
                xtx[i][j] += row[i] * row[j];
            }
        }
    }
    for i in 0..n {
        xtx[i][i] += lambda;
    }

    gauss_jordan(&mut xtx, &mut xty)
}

fn gauss_jordan(a: &mut [Vec<f64>], b: &mut [f64]) -> Vec<f64> {
    let n = a.len();
    for i in 0..n {
        let mut pivot = i;
        for k in (i + 1)..n {
            if a[k][i].abs() > a[pivot][i].abs() {
                pivot = k;
            }
        }
        if pivot != i {
            a.swap(i, pivot);
            b.swap(i, pivot);
        }
        let pv = a[i][i];
        if pv.abs() < 1e-12 {
            continue;
        }
        for j in 0..n {
            a[i][j] /= pv;
        }
        b[i] /= pv;
        for k in 0..n {
            if k == i {
                continue;
            }
            let factor = a[k][i];
            if factor == 0.0 {
                continue;
            }
            for j in 0..n {
                a[k][j] -= factor * a[i][j];
            }
            b[k] -= factor * b[i];
        }
    }
    b.to_vec()
}
