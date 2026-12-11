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

    pub(super) fn ref_arg(&self) -> String {
        match self {
            Self::LocalBranch(name) => format!("refs/heads/{name}"),
            Self::RemoteBranch(name) => format!("refs/remotes/{name}"),
            Self::Remote(name) => format!("--remotes={name}"),
            Self::Tag(name) => format!("refs/tags/{name}"),
        }
    }

    pub(super) fn exclude_arg(&self) -> String {
        match self {
            Self::LocalBranch(name) => format!("--exclude=refs/heads/{name}"),
            Self::RemoteBranch(name) => format!("--exclude=refs/remotes/{name}"),
            Self::Remote(name) => format!("--exclude=refs/remotes/{name}/*"),
            Self::Tag(name) => format!("--exclude=refs/tags/{name}"),
        }
    }

    fn exists_in(
        &self,
        branches: &[String],
        remote_branches: &[String],
        remotes: &[RemoteInfo],
        tags: &[String],
    ) -> bool {
        match self {
            Self::LocalBranch(name) => branches.iter().any(|branch| branch == name),
            Self::RemoteBranch(name) => remote_branches.iter().any(|branch| branch == name),
            Self::Remote(name) => {
                remotes.iter().any(|remote| remote.name == *name)
                    || remote_branches.iter().any(|branch| {
                        branch
                            .strip_prefix(name)
                            .is_some_and(|rest| rest.starts_with('/'))
                    })
            }
            Self::Tag(name) => tags.iter().any(|tag| tag == name),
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
        self.solo.push(target);
        self.solo.sort();
        self.solo.dedup();
        true
    }

    pub fn add_solo_targets(
        &mut self,
        targets: impl IntoIterator<Item = VisibilityTarget>,
    ) -> bool {
        let before = self.clone();
        for target in targets {
            self.hidden.retain(|existing| existing != &target);
            if !self.solo.contains(&target) {
                self.solo.push(target);
            }
        }
        self.solo.sort();
        self.solo.dedup();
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

    pub fn prune(
        &mut self,
        branches: &[String],
        remote_branches: &[String],
        remotes: &[RemoteInfo],
        tags: &[String],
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
