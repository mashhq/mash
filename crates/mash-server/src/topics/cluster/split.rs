//! Groups holding two subjects split in two: k-means over too few groups
//! can put two subjects in one, and the topic named after it then joins
//! them with "and" or invents a link between them. A group whose two
//! halves are less alike than one subject's are is split; the smaller half,
//! when one chat alone names it, is then left out by `trimmed`.
use super::{Groups, dot, kmeans};

/// Members a group must have to be split: two halves of two.
const SMALLEST: usize = 4;

/// `groups` with each group whose two k-means halves have centres less
/// than `cohesion` alike split into those halves.
pub(crate) fn split(points: &[&[f32]], groups: Groups, cohesion: f32, seed: u64) -> Groups {
    let mut kept = Groups {
        centres: Vec::new(),
        members: Vec::new(),
    };
    for (centre, members) in groups.centres.into_iter().zip(groups.members) {
        if members.len() >= SMALLEST {
            let inside: Vec<&[f32]> = members.iter().map(|member| points[*member]).collect();
            let halves = kmeans(&inside, 2, &[], seed);
            if let ([a, b], [first, second]) =
                (halves.centres.as_slice(), halves.members.as_slice())
                && dot(a, b) < cohesion
            {
                for (centre, half) in [(a, first), (b, second)] {
                    kept.centres.push(centre.clone());
                    kept.members
                        .push(half.iter().map(|at| members[*at]).collect());
                }
                continue;
            }
        }
        kept.centres.push(centre);
        kept.members.push(members);
    }
    kept
}

/// How alike a group's members are: their mean similarity to its centre.
pub(crate) fn cohesion(points: &[&[f32]], members: &[usize], centre: &[f32]) -> f32 {
    if members.is_empty() {
        return 0.0;
    }
    #[expect(clippy::cast_precision_loss, reason = "a mean over a small group")]
    let count = members.len() as f32;
    members
        .iter()
        .map(|member| dot(points[*member], centre))
        .sum::<f32>()
        / count
}

#[cfg(test)]
mod tests {
    use super::super::normalize;
    use super::*;

    fn unit(values: &[f32]) -> Vec<f32> {
        let mut vector = values.to_vec();
        assert!(normalize(&mut vector));
        vector
    }

    #[test]
    fn a_group_of_two_subjects_splits_and_one_subject_stays_whole() {
        let mut points: Vec<Vec<f32>> = Vec::new();
        for i in 0..6 {
            #[expect(clippy::cast_precision_loss, reason = "a small test offset")]
            let jitter = (i % 3) as f32 * 0.05;
            points.push(unit(&[1.0, jitter, 0.0]));
            points.push(unit(&[jitter, 0.0, 1.0]));
        }
        let refs: Vec<&[f32]> = points.iter().map(Vec::as_slice).collect();
        let all: Vec<usize> = (0..refs.len()).collect();
        let centre = super::super::mean(refs.iter().copied()).unwrap();
        let loose = cohesion(&refs, &all, &centre);
        let mixed = Groups {
            centres: vec![centre],
            members: vec![all],
        };
        let parts = split(&refs, mixed, 0.5, 7);
        assert_eq!(parts.members.len(), 2, "{:?}", parts.members);
        for half in &parts.members {
            let kinds: std::collections::BTreeSet<usize> = half.iter().map(|i| i % 2).collect();
            assert_eq!(kinds.len(), 1, "{half:?}");
            assert!(
                cohesion(
                    &refs,
                    half,
                    &parts.centres[parts.members.iter().position(|m| m == half).unwrap()]
                ) > loose
            );
        }
        // One subject's halves are alike: it stays one group.
        let one: Vec<usize> = (0..refs.len()).step_by(2).collect();
        let centre = super::super::mean(one.iter().map(|i| refs[*i])).unwrap();
        let whole = split(
            &refs,
            Groups {
                centres: vec![centre],
                members: vec![one.clone()],
            },
            0.5,
            7,
        );
        assert_eq!(whole.members, [one]);
    }
}
