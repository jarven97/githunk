use crate::remote::RemoteInfo;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VisibilityTarget {
    LocalBranch(String),
    RemoteBranch(String),
    Remote(String),
    Tag(String),
}

impl VisibilityTarget {
    pub fn label(&self) -> &str {
        match self {
            Self::LocalBranch(name)
            | Self::RemoteBranch(name)
            | Self::Remote(name)
            | Self::Tag(name) => name,
        }
    }

    pub(super) fn matches_ref_name(&self, ref_name: &str) -> bool {
        match self {
            Self::LocalBranch(name) => ref_name
                .strip_prefix("refs/heads/")
                .is_some_and(|branch| branch == name),
            Self::RemoteBranch(name) => ref_name
                .strip_prefix("refs/remotes/")
                .is_some_and(|branch| branch == name),
            Self::Remote(name) => ref_name
                .strip_prefix("refs/remotes/")
                .and_then(|rest| rest.strip_prefix(name.as_str()))
                .is_some_and(|rest| rest.starts_with('/')),
            Self::Tag(name) => ref_name
                .strip_prefix("refs/tags/")
                .is_some_and(|tag| tag == name),
        }
    }

    fn exists_in<S: AsRef<str>>(
        &self,
        branches: &[S],
        remote_branches: &[S],
        remotes: &[RemoteInfo],
        tags: &[S],
    ) -> bool {
        match self {
            Self::LocalBranch(name) => branches.iter().any(|branch| branch.as_ref() == name),
            Self::RemoteBranch(name) => {
                remote_branches.iter().any(|branch| branch.as_ref() == name)
            }
            Self::Remote(name) => {
                remotes.iter().any(|remote| remote.name == *name)
                    || remote_branches.iter().any(|branch| {
                        branch
                            .as_ref()
                            .strip_prefix(name.as_str())
                            .is_some_and(|rest| rest.starts_with('/'))
                    })
            }
            Self::Tag(name) => tags.iter().any(|tag| tag.as_ref() == name),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HistoryVisibility {
    pub solo: Vec<VisibilityTarget>,
    pub hidden: Vec<VisibilityTarget>,
}

impl HistoryVisibility {
    pub fn single_solo(target: VisibilityTarget) -> Self {
        Self {
            solo: vec![target],
            hidden: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.solo.is_empty() && self.hidden.is_empty()
    }

    pub fn is_soloed(&self, target: &VisibilityTarget) -> bool {
        self.solo.contains(target)
    }

    pub fn is_hidden(&self, target: &VisibilityTarget) -> bool {
        self.hidden.contains(target)
    }

    pub fn toggle_solo(&mut self, target: VisibilityTarget) -> bool {
        if let Some(pos) = self.solo.iter().position(|existing| existing == &target) {
            self.solo.remove(pos);
            return true;
        }
        self.hidden.retain(|existing| existing != &target);
        self.solo.clear();
        self.solo.push(target);
        true
    }

    pub fn add_solo_targets(
        &mut self,
        targets: impl IntoIterator<Item = VisibilityTarget>,
    ) -> bool {
        let before = self.clone();
        let mut next_solo: Vec<VisibilityTarget> = targets.into_iter().collect();
        for target in &next_solo {
            self.hidden.retain(|existing| existing != target);
        }
        next_solo.sort();
        next_solo.dedup();
        self.solo = next_solo;
        *self != before
    }

    pub fn toggle_hide(&mut self, target: VisibilityTarget) -> bool {
        if let Some(pos) = self.hidden.iter().position(|existing| existing == &target) {
            self.hidden.remove(pos);
            return true;
        }
        self.solo.retain(|existing| existing != &target);
        self.hidden.push(target);
        self.hidden.sort();
        self.hidden.dedup();
        true
    }

    pub fn clear(&mut self) -> bool {
        if self.is_empty() {
            return false;
        }
        self.solo.clear();
        self.hidden.clear();
        true
    }

    pub fn clear_solo(&mut self) -> bool {
        if self.solo.is_empty() {
            return false;
        }
        self.solo.clear();
        true
    }

    pub fn prune<S: AsRef<str>>(
        &mut self,
        branches: &[S],
        remote_branches: &[S],
        remotes: &[RemoteInfo],
        tags: &[S],
    ) -> bool {
        let before_solo = self.solo.len();
        let before_hidden = self.hidden.len();
        self.solo
            .retain(|target| target.exists_in(branches, remote_branches, remotes, tags));
        self.hidden
            .retain(|target| target.exists_in(branches, remote_branches, remotes, tags));
        self.solo.len() != before_solo || self.hidden.len() != before_hidden
    }

    pub fn rename_remote(&mut self, old: &str, new: &str) -> bool {
        if old == new {
            return false;
        }
        let mut changed = false;
        let old_prefix = format!("{old}/");
        let new_prefix = format!("{new}/");
        for list in [&mut self.solo, &mut self.hidden] {
            for target in list.iter_mut() {
                match target {
                    VisibilityTarget::Remote(name) if name == old => {
                        *name = new.to_owned();
                        changed = true;
                    }
                    VisibilityTarget::RemoteBranch(branch) => {
                        if let Some(rest) = branch.strip_prefix(&old_prefix) {
                            *branch = format!("{new_prefix}{rest}");
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
            list.sort();
            list.dedup();
        }
        changed
    }
}
