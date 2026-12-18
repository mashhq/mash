//! Excess-of-mass selection, root exclusion and noise-preserving row labels.
//! Adapted from sklearn1.9.1 _tree.pyx; see shared retained BSD notices.
use super::*;

pub(super) fn labels(
    tree: &[tree::Branch],
    count: usize,
    work: &Work<'_>,
) -> Result<Vec<Option<usize>>> {
    let nodes = 2 * count + 1;
    let mut births = vec![f64::NAN; nodes];
    births[count] = 0.0;
    let mut stability = vec![0.0; nodes];
    let mut children = vec![[usize::MAX; 2]; nodes];
    let mut largest = count;
    for edge in tree {
        work.check()?;
        births[edge.child] = edge.lambda;
        largest = largest.max(edge.parent).max(edge.child);
        if edge.size > 1 {
            let slots = &mut children[edge.parent];
            let index = usize::from(slots[0] != usize::MAX);
            if slots[index] != usize::MAX {
                return Err(Error::Invalid("density condensed tree is not binary"));
            }
            slots[index] = edge.child;
        }
    }
    for edge in tree {
        work.check()?;
        #[expect(clippy::cast_precision_loss, reason = "at most100000 source rows")]
        {
            stability[edge.parent] += (edge.lambda - births[edge.parent]) * edge.size as f64;
        }
    }
    let mut choose = vec![false; nodes];
    // Children have later IDs. Strict > retains the parent on equality and
    // preserves upstream infinity/NaN comparisons rather than adding epsilon.
    for node in (count + 1..=largest).rev() {
        work.check()?;
        let mut subtree = 0.0;
        for child in children[node].iter().filter(|child| **child != usize::MAX) {
            subtree += stability[*child];
        }
        if subtree > stability[node] {
            stability[node] = subtree;
        } else {
            choose[node] = true;
        }
    }
    let mut selected = vec![false; nodes];
    let mut stack: Vec<_> = children[count]
        .iter()
        .copied()
        .filter(|child| *child != usize::MAX)
        .collect();
    while let Some(node) = stack.pop() {
        work.check()?;
        if choose[node] {
            selected[node] = true;
        } else {
            stack.extend(
                children[node]
                    .iter()
                    .copied()
                    .filter(|child| *child != usize::MAX),
            );
        }
    }
    let mut names = vec![None; nodes];
    let mut label = 0;
    for node in count + 1..nodes {
        if selected[node] {
            names[node] = Some(label);
            label += 1;
        }
    }
    // Unselected children collapse toward their parent. A selected cluster is
    // a barrier, so its points retain it instead of being merged into root.
    let mut parent: Vec<_> = (0..nodes).collect();
    for edge in tree {
        work.check()?;
        if !selected[edge.child] {
            parent[edge.child] = edge.parent;
        }
    }
    let mut result = Vec::with_capacity(count);
    for point in 0..count {
        work.check()?;
        let mut node = point;
        while parent[node] != node {
            work.check()?;
            parent[node] = parent[parent[node]];
            node = parent[node];
        }
        result.push(names[node]);
    }
    Ok(result)
}
