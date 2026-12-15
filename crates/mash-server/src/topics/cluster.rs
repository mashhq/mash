//! Spherical k-means over unit vectors, as Clio forms base clusters, with
//! two changes for a history that is grouped again and again: the first
//! centres are the previous build's, so a rebuild starts where the last one
//! ended and most groups come out the same, and the rest are chosen by
//! k-means++ from a fixed seed, so the same phrases give the same groups.

/// The dot product of two vectors of one length: their cosine similarity
/// when both have unit length.
pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Scale a vector to unit length; false for a zero or non-finite vector.
pub(crate) fn normalize(vector: &mut [f32]) -> bool {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if !norm.is_finite() || norm <= f32::EPSILON {
        return false;
    }
    for value in vector.iter_mut() {
        *value /= norm;
    }
    true
}

/// The unit mean of some vectors, if they do not cancel out.
pub(crate) fn mean<'a>(vectors: impl IntoIterator<Item = &'a [f32]>) -> Option<Vec<f32>> {
    let mut sum: Option<Vec<f32>> = None;
    for vector in vectors {
        match &mut sum {
            Some(sum) => {
                for (total, value) in sum.iter_mut().zip(vector) {
                    *total += value;
                }
            }
            None => sum = Some(vector.to_vec()),
        }
    }
    let mut sum = sum?;
    normalize(&mut sum).then_some(sum)
}

/// Groups of points: each group's members and unit centre.
#[derive(Debug, Clone)]
pub(crate) struct Groups {
    pub(crate) centres: Vec<Vec<f32>>,
    pub(crate) members: Vec<Vec<usize>>,
}

/// A small deterministic generator (SplitMix64): the same seed chooses the
/// same centres.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in [0, 1).
    #[expect(
        clippy::cast_precision_loss,
        reason = "53 random bits make a uniform double"
    )]
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Candidates each new k-means++ centre is chosen from.
const CANDIDATES: usize = 3;

/// A point drawn with probability in proportion to its distance from the
/// centres so far; any point when every one is on a centre.
fn draw(random: &mut Seeded, nearest: &[f32], total: f64) -> usize {
    if total <= f64::EPSILON {
        return usize::try_from(random.next() % nearest.len() as u64).unwrap_or(0);
    }
    let mut target = random.unit() * total;
    for (index, d) in nearest.iter().enumerate() {
        target -= f64::from(*d);
        if target <= 0.0 {
            return index;
        }
    }
    nearest.len() - 1
}

/// How many passes k-means makes at most.
const PASSES: usize = 25;

/// Group `points` (unit vectors) into at most `k` groups, starting from
/// `previous` centres, best first, and filling up with k-means++. Empty
/// groups are dropped, so fewer may come back.
pub(crate) fn kmeans(points: &[&[f32]], k: usize, previous: &[Vec<f32>], seed: u64) -> Groups {
    let k = k.clamp(1, points.len().max(1));
    if points.is_empty() {
        return Groups {
            centres: Vec::new(),
            members: Vec::new(),
        };
    }
    let mut centres: Vec<Vec<f32>> = previous.iter().take(k).cloned().collect();
    let mut random = Seeded(seed);
    let mut nearest: Vec<f32> = points
        .iter()
        .map(|point| distance(point, &centres))
        .collect();
    // Greedy k-means++: of a few candidates drawn by their distance to
    // the centres so far, the one that leaves the points closest.
    while centres.len() < k {
        let total: f64 = nearest.iter().map(|d| f64::from(*d)).sum();
        let mut best: Option<(f64, usize, Vec<f32>)> = None;
        for _ in 0..CANDIDATES {
            let chosen = draw(&mut random, &nearest, total);
            let left: Vec<f32> = points
                .iter()
                .zip(&nearest)
                .map(|(point, d)| d.min(1.0 - dot(point, points[chosen])))
                .collect();
            let potential: f64 = left.iter().map(|d| f64::from(*d)).sum();
            if best.as_ref().is_none_or(|(kept, ..)| potential < *kept) {
                best = Some((potential, chosen, left));
            }
        }
        let Some((_, chosen, left)) = best else { break };
        nearest = left;
        centres.push(points[chosen].to_vec());
    }
    let mut assignment = vec![usize::MAX; points.len()];
    for _ in 0..PASSES {
        let next = assign(points, &centres);
        let moved = next.iter().zip(&assignment).filter(|(a, b)| a != b).count();
        assignment = next;
        centres = recentre(points, &assignment, &centres);
        if moved * 200 <= points.len() {
            break;
        }
    }
    let mut members = vec![Vec::new(); centres.len()];
    for (point, group) in assignment.iter().enumerate() {
        members[*group].push(point);
    }
    let (centres, members): (Vec<_>, Vec<_>) = centres
        .into_iter()
        .zip(members)
        .filter(|(_, members)| !members.is_empty())
        .unzip();
    Groups { centres, members }
}

/// One minus the best similarity to any centre: 1 with none yet.
fn distance(point: &[f32], centres: &[Vec<f32>]) -> f32 {
    centres
        .iter()
        .map(|centre| 1.0 - dot(point, centre))
        .fold(1.0, f32::min)
        .max(0.0)
}

/// The nearest centre of every point, worked out on every processor.
fn assign(points: &[&[f32]], centres: &[Vec<f32>]) -> Vec<usize> {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let size = points.len().div_ceil(threads).max(256);
    std::thread::scope(|scope| {
        let parts: Vec<_> = points
            .chunks(size)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|p| nearest(p, centres).0)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap_or_default())
            .collect()
    })
}

/// The nearest centre to a point and its similarity.
pub(crate) fn nearest(point: &[f32], centres: &[Vec<f32>]) -> (usize, f32) {
    centres
        .iter()
        .enumerate()
        .map(|(index, centre)| (index, dot(point, centre)))
        .fold((0, f32::NEG_INFINITY), |best, next| {
            if next.1 > best.1 { next } else { best }
        })
}

/// Each group's unit mean; a group left empty keeps its centre.
fn recentre(points: &[&[f32]], assignment: &[usize], centres: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let mut sums = vec![vec![0.0f32; centres.first().map_or(0, Vec::len)]; centres.len()];
    for (point, group) in points.iter().zip(assignment) {
        for (total, value) in sums[*group].iter_mut().zip(point.iter()) {
            *total += value;
        }
    }
    sums.into_iter()
        .zip(centres)
        .map(|(mut sum, old)| {
            if normalize(&mut sum) {
                sum
            } else {
                old.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(values: &[f32]) -> Vec<f32> {
        let mut vector = values.to_vec();
        assert!(normalize(&mut vector));
        vector
    }

    #[test]
    fn kmeans_separates_clear_groups_and_repeats_itself() {
        let points: Vec<Vec<f32>> = (0..30)
            .map(|i| {
                #[expect(clippy::cast_precision_loss, reason = "a small test offset")]
                let jitter = (i % 5) as f32 * 0.01;
                match i % 3 {
                    0 => unit(&[1.0, jitter, 0.0]),
                    1 => unit(&[jitter, 1.0, 0.0]),
                    _ => unit(&[0.0, jitter, 1.0]),
                }
            })
            .collect();
        let refs: Vec<&[f32]> = points.iter().map(Vec::as_slice).collect();
        let groups = kmeans(&refs, 3, &[], 7);
        assert_eq!(groups.members.len(), 3);
        for members in &groups.members {
            let kinds: std::collections::BTreeSet<usize> = members.iter().map(|i| i % 3).collect();
            assert_eq!(kinds.len(), 1, "{members:?}");
            assert_eq!(members.len(), 10);
        }
        let again = kmeans(&refs, 3, &[], 7);
        assert_eq!(again.members, groups.members);
        // Started from the centres it ended with, it ends in the same place.
        let resumed = kmeans(&refs, 3, &groups.centres, 99);
        assert_eq!(resumed.members, groups.members);
    }

    #[test]
    fn kmeans_never_returns_more_groups_than_points_or_an_empty_one() {
        let points = [unit(&[1.0, 0.0]), unit(&[1.0, 0.0])];
        let refs: Vec<&[f32]> = points.iter().map(Vec::as_slice).collect();
        let groups = kmeans(&refs, 5, &[], 1);
        assert!(groups.members.iter().all(|members| !members.is_empty()));
        assert_eq!(groups.members.iter().map(Vec::len).sum::<usize>(), 2);
        assert_eq!(kmeans(&[], 3, &[], 1).members.len(), 0);
    }
}
