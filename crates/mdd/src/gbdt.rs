//! Pure-Rust evaluator for the exported LightGBM ensemble and its isotonic calibrator.
//!
//! The model file is the JSON written by `ml/mdd/train.py::export`: a pruned
//! `Booster.dump_model()` (only the fields prediction needs) plus calibration,
//! threshold and L1 substitution maps. Decisions follow LightGBM's
//! `Tree::NumericalDecision` / `Tree::CategoricalDecision`.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::MddError;

/// Format tag written by `train.py`.
pub(crate) const FORMAT: &str = "clearspeak-mdd-gbdt-v1";
/// Format tag of models with segment + context features (`train.py --v2`).
pub(crate) const FORMAT_V2: &str = "clearspeak-mdd-gbdt-v2";
/// Format tag of the two-head, three-level models (`train_v3.py`, interface 4).
pub(crate) const FORMAT_V3: &str = "clearspeak-mdd-gbdt-v3";
/// Interface number a v3 model file must declare.
pub(crate) const INTERFACE_V3: u32 = 4;

/// Just the format tag, to pick the schema.
#[derive(Debug, Deserialize)]
pub(crate) struct FormatOnly {
    pub format: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ModelFile {
    pub format: String,
    pub version: String,
    pub feature_names: Vec<String>,
    pub phones: Vec<String>,
    pub none_id: u32,
    pub no_sub_margin: f32,
    pub threshold: f64,
    pub calibration: CalibrationFile,
    pub l1_substitutions: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub lightgbm: LgbFile,
}

/// A v3 model file: two heads, a threshold table per strictness and the
/// acoustic model the features came from.
#[derive(Debug, Deserialize)]
pub(crate) struct ModelFileV3 {
    pub format: String,
    pub interface: u32,
    pub version: String,
    pub feature_source: FeatureSourceFile,
    pub feature_names: Vec<String>,
    pub phones: Vec<String>,
    pub none_id: u32,
    pub no_sub_margin: f32,
    /// Tree ensembles; each head names one by index (the ordinal model is shared).
    pub ensembles: Vec<LgbFile>,
    pub heads: HeadsFile,
    pub strictness: BTreeMap<String, ThresholdsFile>,
    pub l1_substitutions: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct FeatureSourceFile {
    pub model: String,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct HeadsFile {
    pub accented: HeadFile,
    pub wrong: HeadFile,
}

#[derive(Debug, Deserialize)]
pub(crate) struct HeadFile {
    /// `logistic` (binary head: sigmoid of the raw score) or `negate` (ordinal
    /// regression on accuracy: minus the prediction) before the calibrator.
    pub link: String,
    /// Index into [`ModelFileV3::ensembles`].
    pub ensemble: usize,
    pub calibration: CalibrationFile,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ThresholdsFile {
    pub accented: f64,
    pub wrong: f64,
    pub unjudged_below: f64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CalibrationFile {
    pub kind: String,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LgbFile {
    pub objective: String,
    pub num_class: u32,
    pub feature_names: Vec<String>,
    pub tree_info: Vec<TreeInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct TreeInfo {
    pub tree_structure: NodeFile,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum NodeFile {
    Split {
        split_feature: usize,
        threshold: serde_json::Value,
        decision_type: String,
        /// Omitted by v3 files where it cannot matter (categorical splits and
        /// `missing_type` `None`).
        #[serde(default)]
        default_left: bool,
        #[serde(default = "missing_none")]
        missing_type: String,
        left_child: Box<NodeFile>,
        right_child: Box<NodeFile>,
    },
    Leaf {
        leaf_value: f64,
    },
}

fn missing_none() -> String {
    "None".into()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Missing {
    None,
    Zero,
    NaN,
}

#[derive(Debug, Clone)]
enum Test {
    Num {
        threshold: f64,
        default_left: bool,
        missing: Missing,
    },
    /// Go left when the integer category is in the set.
    Cat(Vec<i64>),
}

/// Child reference: an index into `nodes` or into `leaves`.
#[derive(Debug, Clone, Copy)]
enum Child {
    Node(u32),
    Leaf(u32),
}

#[derive(Debug, Clone)]
struct Node {
    feature: u32,
    test: Test,
    left: Child,
    right: Child,
}

#[derive(Debug, Clone)]
struct Tree {
    nodes: Vec<Node>,
    leaves: Vec<f64>,
    root: Child,
}

/// A binary-objective tree ensemble.
#[derive(Debug, Clone)]
pub(crate) struct Ensemble {
    trees: Vec<Tree>,
    n_features: usize,
}

/// Threshold below which LightGBM treats a value as zero (`kZeroThreshold`).
const ZERO_THRESHOLD: f64 = 1e-35;

impl Ensemble {
    pub(crate) fn from_file(m: LgbFile, n_features: usize) -> Result<Self, MddError> {
        Self::from_file_with(m, n_features, false)
    }

    /// As [`Ensemble::from_file`]; `regression` also accepts an L2 regression
    /// objective (the ordinal head of a v3 model).
    pub(crate) fn from_file_with(
        m: LgbFile,
        n_features: usize,
        regression: bool,
    ) -> Result<Self, MddError> {
        let ok = m.objective.starts_with("binary")
            || (regression && m.objective.starts_with("regression"));
        if !ok || m.num_class != 1 {
            return Err(MddError::Invalid(format!(
                "unsupported objective {:?} with {} classes",
                m.objective, m.num_class
            )));
        }
        let trees = m
            .tree_info
            .into_iter()
            .map(|t| build_tree(t.tree_structure, n_features))
            .collect::<Result<Vec<_>, _>>()?;
        if trees.is_empty() {
            return Err(MddError::Invalid("model has no trees".into()));
        }
        Ok(Self { trees, n_features })
    }

    /// Raw score (log-odds): the sum of every tree's leaf value.
    pub(crate) fn raw_score(&self, x: &[f64]) -> f64 {
        debug_assert_eq!(x.len(), self.n_features);
        self.trees.iter().map(|t| t.eval(x)).sum()
    }
}

impl Tree {
    fn eval(&self, x: &[f64]) -> f64 {
        let mut at = self.root;
        loop {
            match at {
                Child::Leaf(i) => return self.leaves[i as usize],
                Child::Node(i) => {
                    let n = &self.nodes[i as usize];
                    let v = x[n.feature as usize];
                    at = if go_left(&n.test, v) { n.left } else { n.right };
                }
            }
        }
    }
}

fn go_left(test: &Test, v: f64) -> bool {
    match test {
        Test::Num {
            threshold,
            default_left,
            missing,
        } => {
            let mut v = v;
            if v.is_nan() && *missing != Missing::NaN {
                v = 0.0;
            }
            if (*missing == Missing::Zero && v.abs() <= ZERO_THRESHOLD)
                || (*missing == Missing::NaN && v.is_nan())
            {
                return *default_left;
            }
            v <= *threshold
        }
        Test::Cat(set) => {
            if v.is_nan() || v < 0.0 {
                return false;
            }
            // LightGBM truncates the value to int before the bitset lookup.
            set.contains(&(v as i64))
        }
    }
}

fn build_tree(root: NodeFile, n_features: usize) -> Result<Tree, MddError> {
    let mut t = Tree {
        nodes: Vec::new(),
        leaves: Vec::new(),
        root: Child::Leaf(0),
    };
    t.root = add(&mut t, root, n_features, 0)?;
    Ok(t)
}

fn add(t: &mut Tree, n: NodeFile, n_features: usize, depth: usize) -> Result<Child, MddError> {
    if depth > 256 {
        return Err(MddError::Invalid("tree too deep".into()));
    }
    match n {
        NodeFile::Leaf { leaf_value } => {
            if !leaf_value.is_finite() {
                return Err(MddError::Invalid("non-finite leaf value".into()));
            }
            t.leaves.push(leaf_value);
            Ok(Child::Leaf((t.leaves.len() - 1) as u32))
        }
        NodeFile::Split {
            split_feature,
            threshold,
            decision_type,
            default_left,
            missing_type,
            left_child,
            right_child,
        } => {
            if split_feature >= n_features {
                return Err(MddError::Invalid(format!(
                    "split on feature {split_feature}, model has {n_features}"
                )));
            }
            let missing = match missing_type.as_str() {
                "None" => Missing::None,
                "Zero" => Missing::Zero,
                "NaN" => Missing::NaN,
                other => return Err(MddError::Invalid(format!("missing_type {other:?}"))),
            };
            let test = match decision_type.as_str() {
                "<=" => Test::Num {
                    threshold: threshold
                        .as_f64()
                        .ok_or_else(|| MddError::Invalid("numeric threshold".into()))?,
                    default_left,
                    missing,
                },
                "==" => {
                    let s = match &threshold {
                        serde_json::Value::String(s) => s.clone(),
                        serde_json::Value::Number(n) => n.to_string(),
                        _ => return Err(MddError::Invalid("categorical threshold".into())),
                    };
                    let set = s
                        .split("||")
                        .map(|c| c.trim().parse::<i64>())
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|e| MddError::Invalid(format!("categorical threshold: {e}")))?;
                    Test::Cat(set)
                }
                other => return Err(MddError::Invalid(format!("decision_type {other:?}"))),
            };
            let idx = t.nodes.len();
            t.nodes.push(Node {
                feature: split_feature as u32,
                test,
                left: Child::Leaf(0),
                right: Child::Leaf(0),
            });
            let left = add(t, *left_child, n_features, depth + 1)?;
            let right = add(t, *right_child, n_features, depth + 1)?;
            t.nodes[idx].left = left;
            t.nodes[idx].right = right;
            Ok(Child::Node(idx as u32))
        }
    }
}

/// Isotonic calibration as fitted by scikit-learn, applied like `np.interp`
/// (clipped to the end values outside the fitted range).
#[derive(Debug, Clone)]
pub(crate) struct Isotonic {
    x: Vec<f64>,
    y: Vec<f64>,
}

impl Isotonic {
    pub(crate) fn from_file(c: CalibrationFile) -> Result<Self, MddError> {
        if c.kind != "isotonic" || c.x.is_empty() || c.x.len() != c.y.len() {
            return Err(MddError::Invalid("bad calibration table".into()));
        }
        if c.x.windows(2).any(|w| w[1] < w[0]) || c.x.iter().chain(&c.y).any(|v| !v.is_finite()) {
            return Err(MddError::Invalid(
                "calibration x must be sorted and finite".into(),
            ));
        }
        Ok(Self { x: c.x, y: c.y })
    }

    pub(crate) fn apply(&self, p: f64) -> f64 {
        let (x, y) = (&self.x, &self.y);
        let n = x.len();
        if p <= x[0] {
            return y[0];
        }
        if p >= x[n - 1] {
            return y[n - 1];
        }
        // largest j with x[j] <= p; p < x[n-1] so j + 1 < n
        let j = x.partition_point(|v| *v <= p) - 1;
        let dx = x[j + 1] - x[j];
        if dx <= 0.0 {
            return y[j];
        }
        y[j] + (y[j + 1] - y[j]) / dx * (p - x[j])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isotonic_interpolates_and_clips() {
        let c = Isotonic {
            x: vec![0.1, 0.5, 0.9],
            y: vec![0.0, 0.4, 1.0],
        };
        assert_eq!(c.apply(0.0), 0.0);
        assert_eq!(c.apply(1.0), 1.0);
        assert!((c.apply(0.3) - 0.2).abs() < 1e-12);
        assert!((c.apply(0.5) - 0.4).abs() < 1e-12);
    }

    #[test]
    fn decisions_follow_lightgbm() {
        let num = Test::Num {
            threshold: 1.5,
            default_left: true,
            missing: Missing::NaN,
        };
        assert!(go_left(&num, 1.5));
        assert!(!go_left(&num, 1.6));
        assert!(go_left(&num, f64::NAN));
        let cat = Test::Cat(vec![1, 3]);
        assert!(go_left(&cat, 3.0));
        assert!(!go_left(&cat, 2.0));
        assert!(!go_left(&cat, -1.0));
    }
}
