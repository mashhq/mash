use super::super::Work;
use super::super::matrix::{Csr, Dense};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Fixtures {
    pub vocabulary: Vec<Vocabulary>,
    pub coordinate_descent: Vec<Coordinate>,
    pub row_support: Vec<Support>,
    pub existing_75_unit_support_reference: Corpus,
}

#[derive(Deserialize)]
pub struct Sparse {
    pub shape: [usize; 2],
    pub indptr: Vec<usize>,
    pub indices: Vec<usize>,
    pub data: Vec<f64>,
}

impl Sparse {
    pub fn matrix(&self, work: &Work<'_>) -> Csr {
        Csr::new(
            self.shape[0],
            self.shape[1],
            self.indptr.clone(),
            self.indices.clone(),
            self.data.clone(),
            work,
        )
        .unwrap()
    }
}

#[derive(Deserialize)]
pub struct Vocabulary {
    pub id: String,
    pub contents: Vec<String>,
    pub results: Vec<Features>,
}

#[derive(Deserialize)]
pub struct Features {
    pub counts: bool,
    pub words: Option<Vec<String>>,
    pub matrix: Option<Sparse>,
    pub usable: Option<Vec<bool>>,
    pub error: Option<Failure>,
}

#[derive(Deserialize)]
pub struct Failure {
    pub code: String,
}

#[derive(Deserialize)]
pub struct Coordinate {
    pub id: String,
    pub matrix: Sparse,
    pub initial_w: Vec<Vec<f64>>,
    pub initial_h: Vec<Vec<f64>>,
    pub fits: Vec<Fit>,
    pub first_two_projected_gradient_sweeps: Vec<Sweep>,
}

#[derive(Deserialize)]
pub struct Fit {
    pub max_iter: usize,
    pub tol: f64,
    pub n_iter: usize,
    pub w: Vec<Vec<f64>>,
    pub h: Vec<Vec<f64>>,
    pub half_squared_error: f64,
    pub supported: Vec<bool>,
}

#[derive(Deserialize)]
pub struct Sweep {
    pub total: f64,
}

#[derive(Deserialize)]
pub struct Support {
    pub matrix: Sparse,
    pub w: Vec<Vec<f64>>,
    pub h: Vec<Vec<f64>>,
    pub supported: Vec<bool>,
}

#[derive(Deserialize)]
pub struct Corpus {
    pub contents: Vec<String>,
    pub matrix: Sparse,
    pub words: Vec<String>,
    pub fits: Vec<CorpusFit>,
}

#[derive(Deserialize)]
pub struct CorpusFit {
    pub w: Vec<Vec<f64>>,
    pub h: Vec<Vec<f64>>,
    pub supported: Vec<bool>,
    pub unclassified_ids: Vec<String>,
}

pub fn load() -> Fixtures {
    serde_json::from_str(include_str!("fixtures.json")).unwrap()
}

pub fn dense(rows: &[Vec<f64>], work: &Work<'_>) -> Dense {
    Dense::new(
        rows.len(),
        rows[0].len(),
        rows.iter().flatten().copied().collect(),
        work,
    )
    .unwrap()
}
