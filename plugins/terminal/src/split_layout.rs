//! Binary split-pane layout tree for a terminal tab.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAxis {
    /// Side-by-side (left | right).
    Horizontal,
    /// Stacked (top / bottom).
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SplitNode {
    Leaf {
        pane_id: u64,
    },
    Split {
        axis: SplitAxis,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
        ratio: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SplitTree {
    root: SplitNode,
}

impl SplitTree {
    pub fn new(root_pane_id: u64) -> Self {
        Self {
            root: SplitNode::Leaf {
                pane_id: root_pane_id,
            },
        }
    }

    pub fn root(&self) -> &SplitNode {
        &self.root
    }

    pub fn pane_count(&self) -> usize {
        Self::count_node(&self.root)
    }

    fn count_node(node: &SplitNode) -> usize {
        match node {
            SplitNode::Leaf { .. } => 1,
            SplitNode::Split { first, second, .. } => {
                Self::count_node(first) + Self::count_node(second)
            }
        }
    }

    pub fn pane_ids(&self) -> Vec<u64> {
        let mut ids = Vec::new();
        Self::collect_ids(&self.root, &mut ids);
        ids
    }

    fn collect_ids(node: &SplitNode, out: &mut Vec<u64>) {
        match node {
            SplitNode::Leaf { pane_id } => out.push(*pane_id),
            SplitNode::Split { first, second, .. } => {
                Self::collect_ids(first, out);
                Self::collect_ids(second, out);
            }
        }
    }

    pub fn split_pane(&mut self, target_pane_id: u64, axis: SplitAxis, new_pane_id: u64) -> bool {
        Self::split_node(&mut self.root, target_pane_id, axis, new_pane_id)
    }

    fn split_node(
        node: &mut SplitNode,
        target_pane_id: u64,
        axis: SplitAxis,
        new_pane_id: u64,
    ) -> bool {
        match node {
            SplitNode::Leaf { pane_id } if *pane_id == target_pane_id => {
                let existing = SplitNode::Leaf { pane_id: *pane_id };
                let added = SplitNode::Leaf {
                    pane_id: new_pane_id,
                };
                *node = SplitNode::Split {
                    axis,
                    first: Box::new(existing),
                    second: Box::new(added),
                    ratio: 0.5,
                };
                true
            }
            SplitNode::Leaf { .. } => false,
            SplitNode::Split { first, second, .. } => {
                Self::split_node(first, target_pane_id, axis, new_pane_id)
                    || Self::split_node(second, target_pane_id, axis, new_pane_id)
            }
        }
    }

    /// Removes `target_pane_id` from the tree, collapsing its parent split.
    /// Returns the recommended next active pane ID, or `None` if `target_pane_id`
    /// is the only pane in the tree or not found.
    pub fn close_pane(&mut self, target_pane_id: u64) -> Option<u64> {
        if self.pane_count() <= 1 {
            return None;
        }
        let ids_before = self.pane_ids();
        let pos = ids_before.iter().position(|&id| id == target_pane_id)?;
        let fallback_next = if pos + 1 < ids_before.len() {
            ids_before[pos + 1]
        } else {
            ids_before[pos.saturating_sub(1)]
        };
        if Self::remove_node(&mut self.root, target_pane_id) {
            Some(fallback_next)
        } else {
            None
        }
    }

    fn remove_node(node: &mut SplitNode, target_pane_id: u64) -> bool {
        match node {
            SplitNode::Leaf { .. } => false,
            SplitNode::Split { first, second, .. } => {
                if matches!(first.as_ref(), SplitNode::Leaf { pane_id } if *pane_id == target_pane_id)
                {
                    let replacement = std::mem::replace(
                        second.as_mut(),
                        SplitNode::Leaf { pane_id: 0 },
                    );
                    *node = replacement;
                    return true;
                }
                if matches!(second.as_ref(), SplitNode::Leaf { pane_id } if *pane_id == target_pane_id)
                {
                    let replacement = std::mem::replace(
                        first.as_mut(),
                        SplitNode::Leaf { pane_id: 0 },
                    );
                    *node = replacement;
                    return true;
                }
                Self::remove_node(first, target_pane_id)
                    || Self::remove_node(second, target_pane_id)
            }
        }
    }

    pub fn adjacent_pane(&self, current_pane_id: u64, delta: isize) -> Option<u64> {
        let ids = self.pane_ids();
        if ids.len() <= 1 {
            return None;
        }
        let pos = ids.iter().position(|&id| id == current_pane_id)?;
        let next = ((pos as isize + delta).rem_euclid(ids.len() as isize)) as usize;
        ids.get(next).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_close_preserve_tree_invariants_and_focus_order() {
        let mut tree = SplitTree::new(1);
        assert_eq!(tree.pane_count(), 1);
        assert_eq!(tree.close_pane(1), None);

        assert!(tree.split_pane(1, SplitAxis::Horizontal, 2));
        assert!(tree.split_pane(2, SplitAxis::Vertical, 3));
        assert_eq!(tree.pane_ids(), vec![1, 2, 3]);
        assert_eq!(tree.adjacent_pane(1, 1), Some(2));
        assert_eq!(tree.adjacent_pane(1, -1), Some(3));

        assert_eq!(tree.close_pane(2), Some(3));
        assert_eq!(tree.pane_ids(), vec![1, 3]);

        assert_eq!(tree.close_pane(3), Some(1));
        assert_eq!(tree.pane_ids(), vec![1]);
        assert_eq!(tree.pane_count(), 1);
    }
}
