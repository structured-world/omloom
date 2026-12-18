//! Recorded dependency-path disjointness, not live electrical redundancy.
use super::{Decision, Invalid, Reason};

pub const MAX_NODES: usize = 128;
pub const MAX_EDGES: usize = 256;
pub const MAX_SOURCES: usize = 8;

/// An authorized, bounded graph in one read snapshot. An edge points upstream.
pub struct Graph<'a> {
    pub complete: &'a [bool],
    pub edges: &'a [(usize, usize)],
    pub sources: &'a [usize],
    pub boundaries: &'a [usize],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assessment {
    pub decision: Decision,
    pub subject: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WitnessPath {
    pub source: usize,
    nodes: [u8; MAX_NODES],
    len: usize,
}
impl WitnessPath {
    pub fn nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes[..self.len]
            .iter()
            .rev()
            .map(|&node| usize::from(node))
    }
}
fn assessment(decision: Decision, subject: Option<usize>) -> Assessment {
    Assessment { decision, subject }
}

impl Graph<'_> {
    /// Reconstruct at most two simple chains to a proven or uncertain subject.
    /// The same bounded authorized adjacency is used; no paths are enumerated.
    pub fn witnesses(&self, subject: usize) -> Result<[Option<WitnessPath>; 2], Invalid> {
        let n = self.complete.len();
        if n > MAX_NODES || self.edges.len() > MAX_EDGES || self.sources.len() > MAX_SOURCES {
            return Err(Invalid::Limit);
        }
        if subject >= n
            || self.sources.iter().any(|&i| i >= n)
            || self.edges.iter().any(|&(a, b)| a >= n || b >= n)
        {
            return Err(Invalid::Reversed);
        }
        let mut heads = [MAX_EDGES; MAX_NODES];
        let mut next = [MAX_EDGES; MAX_EDGES];
        for (index, &(child, _)) in self.edges.iter().enumerate().rev() {
            next[index] = heads[child];
            heads[child] = index;
        }
        let mut paths = [None; 2];
        let mut count = 0;
        for (role, &source) in self.sources.iter().enumerate() {
            let mut predecessors = [MAX_NODES; MAX_NODES];
            let mut queue = [0usize; MAX_NODES];
            predecessors[source] = source;
            queue[0] = source;
            let mut read = 0;
            let mut len = 1;
            while read < len && predecessors[subject] == MAX_NODES {
                let child = queue[read];
                read += 1;
                let mut edge = heads[child];
                while edge != MAX_EDGES {
                    let parent = self.edges[edge].1;
                    if predecessors[parent] == MAX_NODES {
                        predecessors[parent] = child;
                        queue[len] = parent;
                        len += 1;
                    }
                    edge = next[edge];
                }
            }
            if predecessors[subject] == MAX_NODES {
                continue;
            }
            let mut path = WitnessPath {
                source: role,
                nodes: [0; MAX_NODES],
                len: 0,
            };
            let mut node = subject;
            loop {
                path.nodes[path.len] = node as u8;
                path.len += 1;
                if node == source {
                    break;
                }
                node = predecessors[node];
            }
            paths[count] = Some(path);
            count += 1;
            if count == paths.len() {
                break;
            }
        }
        Ok(paths)
    }
    /// Missing paths, cycles and unqualified source lists never establish a pass.
    /// The fixed scratch and bounded passes require no allocation or recursion.
    pub fn evaluate(&self) -> Result<Assessment, Invalid> {
        let n = self.complete.len();
        if n == 0 || self.sources.len() < 2 {
            return Err(Invalid::Empty);
        }
        if n > MAX_NODES
            || self.edges.len() > MAX_EDGES
            || self.sources.len() > MAX_SOURCES
            || self.boundaries.len() > MAX_SOURCES
        {
            return Err(Invalid::Limit);
        }
        if self.sources.iter().chain(self.boundaries).any(|&i| i >= n)
            || self.edges.iter().any(|&(a, b)| a >= n || b >= n)
        {
            return Err(Invalid::Reversed);
        }
        let mut masks = [0u8; MAX_NODES];
        for (role, &source) in self.sources.iter().enumerate() {
            if masks[source] != 0 {
                return Ok(assessment(Decision::FAIL, Some(source)));
            }
            masks[source] = 1 << role;
        }
        for _ in 0..n {
            let mut changed = false;
            for &(child, parent) in self.edges {
                let mask = masks[parent] | masks[child];
                if mask.count_ones() > 1 {
                    return Ok(assessment(Decision::FAIL, Some(parent)));
                }
                if mask != masks[parent] {
                    masks[parent] = mask;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut valid = [false; MAX_NODES];
        for i in 0..n {
            if masks[i] == 0 {
                continue;
            }
            if !self.complete[i] {
                return Ok(assessment(Decision::unknown(Reason::Missing), Some(i)));
            }
            let boundary = self.boundaries.contains(&i);
            let upstream = self.edges.iter().any(|&(child, _)| child == i);
            if boundary == upstream {
                return Ok(assessment(
                    Decision::unknown(Reason::ScopeMismatch),
                    Some(i),
                ));
            }
            valid[i] = boundary;
        }
        for _ in 0..n {
            let mut changed = false;
            for i in 0..n {
                if masks[i] == 0 || valid[i] {
                    continue;
                }
                let mut ready = true;
                for &(child, parent) in self.edges {
                    if child == i && !valid[parent] {
                        ready = false;
                        break;
                    }
                }
                if ready {
                    valid[i] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for &source in self.sources {
            if !valid[source] {
                let mut seen = [false; MAX_NODES];
                let mut node = source;
                while !seen[node] {
                    seen[node] = true;
                    node = self
                        .edges
                        .iter()
                        .find(|&&(child, parent)| child == node && !valid[parent])
                        .ok_or(Invalid::Reversed)?
                        .1;
                }
                return Ok(assessment(Decision::unknown(Reason::Cycle), Some(node)));
            }
        }
        Ok(assessment(Decision::PASS, None))
    }
}

#[cfg(test)]
mod tests;
