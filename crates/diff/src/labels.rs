use std::rc::Rc;

use gpui_kit::SharedString;

pub type CountLabelFn = Rc<dyn Fn(usize) -> SharedString>;

/// Customizable UI copy for [`crate::NativeDiff`].
///
/// Defaults to concise English strings so `gpui-diff` works standalone without
/// any application-specific i18n runtime.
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
            viewed: SharedString::from("Viewed"),
            expand_up: Rc::new(|n| SharedString::from(format!("↑ Expand {n} lines"))),
            expand_down: Rc::new(|n| SharedString::from(format!("↓ Expand {n} lines"))),
            expand_all: Rc::new(|n| SharedString::from(format!("Expand all ({n})"))),
            binary_file: SharedString::from("Binary file not shown"),
            large_file: SharedString::from("Large file diff hidden"),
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
