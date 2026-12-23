use std::rc::Rc;

use gpui_kit::SharedString;

pub type CountLabelFn = Rc<dyn Fn(usize) -> SharedString>;

/// Customizable UI copy for [`crate::NativeDiff`].
///
/// Defaults to `githunk-diff`'s built-in `rust-i18n` catalog (synced via
/// [`crate::set_locale`]) and allows optional per-instance overrides.
#[derive(Clone)]
pub struct DiffLabels {
    pub viewed: SharedString,
    pub expand_up: CountLabelFn,
    pub expand_down: CountLabelFn,
    pub expand_all: CountLabelFn,
    pub binary_file: SharedString,
    pub large_file: SharedString,
}

impl Default for DiffLabels {
    fn default() -> Self {
        Self {
            viewed: crate::t!("diff.viewed").to_string().into(),
            expand_up: Rc::new(|n| crate::t!("diff.expand_up", count = n).to_string().into()),
            expand_down: Rc::new(|n| crate::t!("diff.expand_down", count = n).to_string().into()),
            expand_all: Rc::new(|n| crate::t!("diff.expand_all", count = n).to_string().into()),
            binary_file: crate::t!("diff.binary_file").to_string().into(),
            large_file: crate::t!("diff.large_file").to_string().into(),
        }
    }
}

impl DiffLabels {
    pub fn viewed(mut self, label: impl Into<SharedString>) -> Self {
        self.viewed = label.into();
        self
    }

    pub fn expand_up(mut self, f: impl Fn(usize) -> SharedString + 'static) -> Self {
        self.expand_up = Rc::new(f);
        self
    }

    pub fn expand_down(mut self, f: impl Fn(usize) -> SharedString + 'static) -> Self {
        self.expand_down = Rc::new(f);
        self
    }

    pub fn expand_all(mut self, f: impl Fn(usize) -> SharedString + 'static) -> Self {
        self.expand_all = Rc::new(f);
        self
    }

    pub fn binary_file(mut self, label: impl Into<SharedString>) -> Self {
        self.binary_file = label.into();
        self
    }

    pub fn large_file(mut self, label: impl Into<SharedString>) -> Self {
        self.large_file = label.into();
        self
    }
}
