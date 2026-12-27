use std::cell::RefCell;
use std::rc::Rc;

use githunk_plugin_api::ServiceKey;

/// Host-provided mutable slot holding an optional remote/virtual
/// [`githunk_backend::AsyncTerminalExecutor`].
#[derive(Default)]
pub struct HostTerminalExecutor {
    executor: RefCell<Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>>,
}

impl HostTerminalExecutor {
    pub fn new(executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>) -> Self {
        Self {
            executor: RefCell::new(executor),
        }
    }

    pub fn get(&self) -> Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>> {
        self.executor.borrow().clone()
    }

    pub fn set(&self, executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>) {
        *self.executor.borrow_mut() = executor;
    }
}

/// [`ServiceKey`] for discovering the host's [`HostTerminalExecutor`].
pub struct HostTerminalExecutorKey;
impl ServiceKey for HostTerminalExecutorKey {
    type Service = HostTerminalExecutor;
}

/// Host-provided mutable slot holding an optional
/// [`githunk_backend::AsyncActivityBackend`].
#[derive(Default)]
pub struct HostActivityBackend {
    backend: RefCell<Option<Rc<dyn githunk_backend::AsyncActivityBackend>>>,
}

impl HostActivityBackend {
    pub fn new(backend: Option<Rc<dyn githunk_backend::AsyncActivityBackend>>) -> Self {
        Self {
            backend: RefCell::new(backend),
        }
    }

    pub fn get(&self) -> Option<Rc<dyn githunk_backend::AsyncActivityBackend>> {
        self.backend.borrow().clone()
    }

    pub fn set(&self, backend: Option<Rc<dyn githunk_backend::AsyncActivityBackend>>) {
        *self.backend.borrow_mut() = backend;
    }
}

/// [`ServiceKey`] for discovering the host's [`HostActivityBackend`].
pub struct HostActivityBackendKey;
impl ServiceKey for HostActivityBackendKey {
    type Service = HostActivityBackend;
}

/// Optional plugin-provided preference controlling whether Git `.mailmap`
/// resolution should be applied when aggregating author identities.
pub trait MailmapPreferenceProvider: 'static {
    fn use_mailmap(&self) -> bool;
}

/// [`ServiceKey`] for discovering the optional [`MailmapPreferenceProvider`].
pub struct MailmapPreferenceKey;
impl ServiceKey for MailmapPreferenceKey {
    type Service = dyn MailmapPreferenceProvider;
}
