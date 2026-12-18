//! Genuine single-linkage and minimum-size tree condensation, without recursion.
//! Adapted from sklearn1.9.1 _linkage.pyx/_tree.pyx; retained shared BSD notices.
use super::*;
use std::collections::VecDeque;

#[derive(Debug)]
pub(super) struct Join {
    pub left: usize,
    pub right: usize,
    pub distance: f64,
    pub size: usize,
}
#[derive(Debug)]
pub(super) struct Branch {
    pub parent: usize,
    pub child: usize,
    pub lambda: f64,
    pub size: usize,
}

fn root(parent: &mut [usize], mut node: usize) -> usize {
    while parent[node] != node {
        parent[node] = parent[parent[node]];
        node = parent[node];
    }
    node
}

pub(super) fn linkage(edges: &[graph::Edge], count: usize, work: &Work<'_>) -> Result<Vec<Join>> {
    let mut parent: Vec<_> = (0..2 * count - 1).collect();
    let mut sizes = vec![1; 2 * count - 1];
    let mut result = Vec::with_capacity(count - 1);
    for (index, edge) in edges.iter().enumerate() {
        work.check()?;
        let left = root(&mut parent, edge.left);
        let right = root(&mut parent, edge.right);
        let next = count + index;
        let size = sizes[left] + sizes[right];
        result.push(Join {
            left,
            right,
            distance: edge.distance,
            size,
        });
        parent[left] = next;
        parent[right] = next;
        sizes[next] = size;
    }
    Ok(result)
}

// Match the original breadth-first leaf order even when pruning a whole runt.
fn prune(
    hierarchy: &[Join],
    node: usize,
    parent: usize,
    lambda: f64,
    output: &mut Vec<Branch>,
    work: &Work<'_>,
) -> Result<()> {
    let count = hierarchy.len() + 1;
    let mut queue = VecDeque::from([node]);
    while let Some(node) = queue.pop_front() {
        work.check()?;
        if node < count {
            output.push(Branch {
                parent,
                child: node,
                lambda,
                size: 1,
            });
        } else {
            let join = &hierarchy[node - count];
            queue.push_back(join.left);
            queue.push_back(join.right);
        }
    }
    Ok(())
}

pub(super) fn condense(
    hierarchy: &[Join],
    count: usize,
    minimum: usize,
    work: &Work<'_>,
) -> Result<Vec<Branch>> {
    let root = 2 * count - 2;
    let mut relabel = vec![usize::MAX; 2 * count - 1];
    relabel[root] = count;
    let mut next = count + 1;
    let mut output = Vec::with_capacity(2 * count);
    let mut queue = VecDeque::from([root]);
    while let Some(node) = queue.pop_front() {
        work.check()?;
        if node < count {
            continue;
        }
        let join = &hierarchy[node - count];
        let left = join.left;
        let right = join.right;
        let left_size = if left < count {
            1
        } else {
            hierarchy[left - count].size
        };
        let right_size = if right < count {
            1
        } else {
            hierarchy[right - count].size
        };
        let lambda = if join.distance > 0.0 {
            1.0 / join.distance
        } else {
            f64::INFINITY
        };
        let parent = relabel[node];
        match (left_size >= minimum, right_size >= minimum) {
            (true, true) => {
                relabel[left] = next;
                relabel[right] = next + 1;
                output.push(Branch {
                    parent,
                    child: next,
                    lambda,
                    size: left_size,
                });
                output.push(Branch {
                    parent,
                    child: next + 1,
                    lambda,
                    size: right_size,
                });
                next += 2;
                queue.push_back(left);
                queue.push_back(right);
            }
            (false, false) => {
                prune(hierarchy, left, parent, lambda, &mut output, work)?;
                prune(hierarchy, right, parent, lambda, &mut output, work)?;
            }
            (false, true) => {
                relabel[right] = parent;
                prune(hierarchy, left, parent, lambda, &mut output, work)?;
                queue.push_back(right);
            }
            (true, false) => {
                relabel[left] = parent;
                prune(hierarchy, right, parent, lambda, &mut output, work)?;
                queue.push_back(left);
            }
        }
    }
    Ok(output)
}
