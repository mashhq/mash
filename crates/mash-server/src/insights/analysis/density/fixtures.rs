//! Actual sklearn phase records; original Python expectations stay untouched.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Cases {
    pub cases: Vec<Case>,
}
#[derive(Deserialize)]
pub(super) struct Case {
    pub name: String,
    pub dimensions: usize,
    pub fitting_bits: Vec<Vec<u64>>,
    pub min_cluster_size: usize,
    pub min_samples: usize,
    pub expected: Option<Expected>,
}
#[derive(Deserialize)]
pub(super) struct Expected {
    pub labels: Vec<i64>,
    pub core_distances: Vec<f64>,
    pub mutual_reachability: Vec<Vec<f64>>,
    pub mst: Vec<Edge>,
    pub mst_sorted: Vec<Edge>,
    pub single_linkage: Vec<Join>,
    pub condensed_tree: Vec<Branch>,
}
#[derive(Deserialize)]
pub(super) struct Edge {
    current_node: usize,
    next_node: usize,
    distance: f64,
}
#[derive(Deserialize)]
pub(super) struct Join {
    left_node: usize,
    right_node: usize,
    value: f64,
    cluster_size: usize,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Float {
    Number(f64),
    Special(String),
}
impl Float {
    fn value(&self) -> f64 {
        match self {
            Self::Number(value) => *value,
            Self::Special(value) if value == "+inf" => f64::INFINITY,
            Self::Special(value) if value == "-inf" => f64::NEG_INFINITY,
            Self::Special(value) if value == "nan" => f64::NAN,
            Self::Special(value) => panic!("unknown reference float {value}"),
        }
    }
}
#[derive(Deserialize)]
pub(super) struct Branch {
    parent: usize,
    child: usize,
    value: Float,
    cluster_size: usize,
}
impl Case {
    pub fn data(&self) -> Dense {
        Dense {
            rows: self.fitting_bits.len(),
            columns: self.dimensions,
            values: self
                .fitting_bits
                .iter()
                .flatten()
                .copied()
                .map(f64::from_bits)
                .collect(),
        }
    }
}
impl Edge {
    pub fn native(&self) -> graph::Edge {
        graph::Edge {
            left: self.current_node,
            right: self.next_node,
            distance: self.distance,
        }
    }
}
impl Join {
    pub fn native(&self) -> tree::Join {
        tree::Join {
            left: self.left_node,
            right: self.right_node,
            distance: self.value,
            size: self.cluster_size,
        }
    }
}
impl Branch {
    pub fn native(&self) -> tree::Branch {
        tree::Branch {
            parent: self.parent,
            child: self.child,
            lambda: self.value.value(),
            size: self.cluster_size,
        }
    }
}
pub(super) fn load() -> Vec<Case> {
    serde_json::from_str::<Cases>(include_str!("goldens.json"))
        .unwrap()
        .cases
}
pub(super) fn close(actual: f64, expected: f64, context: &str) {
    if expected.is_nan() {
        assert!(actual.is_nan(), "{context}");
    } else if expected.is_infinite() {
        assert_eq!(actual, expected, "{context}");
    } else {
        assert!(
            (actual - expected).abs() <= 1e-13 * expected.abs().max(1.0),
            "{context}: {actual:.17e} != {expected:.17e}"
        );
    }
}
pub(super) fn phases(data: &Dense, case: &Case, work: &Work<'_>) {
    let expected = case.expected.as_ref().unwrap();
    let core = graph::core(data, case.min_samples, work).unwrap();
    for (a, e) in core.iter().zip(&expected.core_distances) {
        close(*a, *e, &case.name);
    }
    for row in 0..data.rows {
        for column in 0..data.rows {
            close(
                core[row]
                    .max(core[column])
                    .max(graph::distance(data.row(row), data.row(column), work).unwrap()),
                expected.mutual_reachability[row][column],
                &format!("{} MR", case.name),
            );
        }
    }
    let mst = graph::mst(data, &core, work).unwrap();
    assert_eq!(mst.len(), expected.mst.len());
    for (a, e) in mst.iter().zip(&expected.mst) {
        assert_eq!(
            (a.left, a.right),
            (e.current_node, e.next_node),
            "{} MST",
            case.name
        );
        close(a.distance, e.distance, &case.name);
    }
    // Test actual tree algorithms against Python's own ordered MST/linkage,
    // independently of the explicit Rust-v1 stable edge-sort migration.
    let reference_edges: Vec<_> = expected.mst_sorted.iter().map(Edge::native).collect();
    let hierarchy = tree::linkage(&reference_edges, data.rows, work).unwrap();
    assert_eq!(hierarchy.len(), expected.single_linkage.len());
    for (a, e) in hierarchy.iter().zip(&expected.single_linkage) {
        assert_eq!(
            (a.left, a.right, a.size),
            (e.left_node, e.right_node, e.cluster_size),
            "{} linkage",
            case.name
        );
        close(a.distance, e.value, &case.name);
    }
    let reference_tree: Vec<_> = expected.single_linkage.iter().map(Join::native).collect();
    let condensed =
        tree::condense(&reference_tree, data.rows, case.min_cluster_size, work).unwrap();
    assert_eq!(
        condensed.len(),
        expected.condensed_tree.len(),
        "{} condensed",
        case.name
    );
    for (a, e) in condensed.iter().zip(&expected.condensed_tree) {
        assert_eq!(
            (a.parent, a.child, a.size),
            (e.parent, e.child, e.cluster_size),
            "{} condensed",
            case.name
        );
        close(a.lambda, e.value.value(), &case.name);
    }
    let reference_condensed: Vec<_> = expected.condensed_tree.iter().map(Branch::native).collect();
    let labels = select::labels(&reference_condensed, data.rows, work).unwrap();
    let reference: Vec<_> = expected
        .labels
        .iter()
        .map(|value| usize::try_from(*value).ok())
        .collect();
    assert_eq!(labels, reference, "{} EOM", case.name);
}
