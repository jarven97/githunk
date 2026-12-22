use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Strongly-typed service key binding a unique marker type `Self` to its exact
/// service trait or concrete type [`Self::Service`].
///
/// For statically wired Rust plugins in `apps/desktop` or `apps/web`, prefer
/// defining a pure contract trait in a lightweight `*_api` crate and passing
/// `Rc<dyn MyService>` directly through constructors at the Composition Root
/// for 100% compile-time dependency verification.
///
/// Use [`ServiceRegistry`] with a [`ServiceKey`] when an optional, loosely
/// coupled capability needs runtime discovery without risking mismatched
/// concrete vs trait-object `TypeId` lookups.
pub trait ServiceKey: 'static {
    type Service: ?Sized + 'static;
}

/// Scope of repositories included in an asynchronous commit activity summary scan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActivitySummaryScope {
    /// Aggregate commit activity across all open and recent local repositories.
    #[default]
    AllRepositories,
    /// Restrict commit activity to the currently active repository tab.
    CurrentRepository,
}

/// Host-provided asynchronous commit activity summary scanner.
///
/// Plugins opt in by calling [`Self::request_summary`]; when the background
/// scan finishes, the host broadcasts [`crate::WorkbenchEvent::ActivitySummaryUpdated`].
pub trait ActivitySummaryService: 'static {
    fn request_summary(&self, scope: ActivitySummaryScope, cx: &mut gpui_kit::App);
}

/// [`ServiceKey`] for discovering the host's optional [`ActivitySummaryService`].
pub struct ActivitySummaryServiceKey;
impl ServiceKey for ActivitySummaryServiceKey {
    type Service = dyn ActivitySummaryService;
}

/// Scope describing which repository tabs are about to be closed when querying
/// registered [`CloseGuard`]s.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloseGuardScope {
    pub closing_all: bool,
    pub closing_repo_ids: Vec<String>,
    pub closing_active_tab: bool,
}

/// Human-readable blocker reported by a [`CloseGuard`] explaining why closing
/// tabs, a window, or the application should prompt for confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseBlocker {
    pub source_id: String,
    pub message: String,
}

/// Guard registered with [`CloseGuardRegistry`] by any plugin or subsystem
/// that owns unsaved work or running tasks and needs to intercept close events.
pub trait CloseGuard: 'static {
    fn check(&self, scope: &CloseGuardScope, cx: &gpui_kit::App) -> Vec<CloseBlocker>;

    fn on_discard(&self, _scope: &CloseGuardScope, _cx: &mut gpui_kit::App) {}
}

/// Host-provided registry of [`CloseGuard`]s queried before closing tabs,
/// closing a window, or quitting the application.
#[derive(Default)]
pub struct CloseGuardRegistry {
    guards: RefCell<Vec<(&'static str, Rc<dyn CloseGuard>)>>,
}

impl CloseGuardRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces the [`CloseGuard`] owned by `owner`.
    pub fn register(&self, owner: &'static str, guard: Rc<dyn CloseGuard>) {
        let mut guards = self.guards.borrow_mut();
        if let Some((_, existing)) = guards.iter_mut().find(|(id, _)| *id == owner) {
            *existing = guard;
        } else {
            guards.push((owner, guard));
        }
    }

    /// Removes all guards owned by `owner`, returning how many were dropped.
    pub fn unregister_by_owner(&self, owner: &str) -> usize {
        let mut guards = self.guards.borrow_mut();
        let before = guards.len();
        guards.retain(|(id, _)| *id != owner);
        before - guards.len()
    }

    /// Collects all [`CloseBlocker`]s across registered guards for `scope`.
    pub fn check(&self, scope: &CloseGuardScope, cx: &gpui_kit::App) -> Vec<CloseBlocker> {
        let guards: Vec<Rc<dyn CloseGuard>> = self
            .guards
            .borrow()
            .iter()
            .map(|(_, guard)| Rc::clone(guard))
            .collect();
        let mut blockers = Vec::new();
        for guard in guards {
            blockers.extend(guard.check(scope, cx));
        }
        blockers
    }

    /// Notifies all registered guards that the user confirmed discarding
    /// unsaved state for `scope`.
    pub fn notify_discarded(&self, scope: &CloseGuardScope, cx: &mut gpui_kit::App) {
        let guards: Vec<Rc<dyn CloseGuard>> = self
            .guards
            .borrow()
            .iter()
            .map(|(_, guard)| Rc::clone(guard))
            .collect();
        for guard in guards {
            guard.on_discard(scope, cx);
        }
    }

    pub fn len(&self) -> usize {
        self.guards.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.guards.borrow().is_empty()
    }
}

/// [`ServiceKey`] for discovering the host's [`CloseGuardRegistry`].
pub struct CloseGuardServiceKey;
impl ServiceKey for CloseGuardServiceKey {
    type Service = CloseGuardRegistry;
}

/// Strongly-typed optional service container keyed by [`ServiceKey`].
///
/// Internally stores a boxed `Rc<K::Service>` so even unsized trait objects
/// (`type Service = dyn ForgeContextProvider`) are stored and retrieved with
/// guaranteed compile-time type agreement.
#[derive(Default)]
pub struct ServiceRegistry {
    services: RefCell<HashMap<TypeId, Box<dyn Any>>>,
    owners: RefCell<HashMap<TypeId, &'static str>>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces the service bound to [`ServiceKey`] `K`.
    pub fn provide<K: ServiceKey>(&self, service: Rc<K::Service>) {
        let type_id = TypeId::of::<K>();
        self.services
            .borrow_mut()
            .insert(type_id, Box::new(service));
        self.owners.borrow_mut().remove(&type_id);
    }

    /// Registers or replaces the service bound to [`ServiceKey`] `K` and
    /// attributes ownership to `owner` so it can be reclaimed on deactivation.
    pub fn provide_owned<K: ServiceKey>(&self, owner: &'static str, service: Rc<K::Service>) {
        let type_id = TypeId::of::<K>();
        self.services
            .borrow_mut()
            .insert(type_id, Box::new(service));
        self.owners.borrow_mut().insert(type_id, owner);
    }

    /// Looks up the service bound to [`ServiceKey`] `K`.
    pub fn get<K: ServiceKey>(&self) -> Option<Rc<K::Service>> {
        self.services
            .borrow()
            .get(&TypeId::of::<K>())
            .and_then(|boxed| boxed.downcast_ref::<Rc<K::Service>>())
            .map(Rc::clone)
    }

    pub fn has<K: ServiceKey>(&self) -> bool {
        self.services.borrow().contains_key(&TypeId::of::<K>())
    }

    pub fn remove<K: ServiceKey>(&self) -> bool {
        let type_id = TypeId::of::<K>();
        self.owners.borrow_mut().remove(&type_id);
        self.services.borrow_mut().remove(&type_id).is_some()
    }

    /// Removes all services owned by `owner`, returning how many were dropped.
    pub fn remove_by_owner(&self, owner: &str) -> usize {
        let ids: Vec<TypeId> = self
            .owners
            .borrow()
            .iter()
            .filter_map(|(id, o)| (*o == owner).then_some(*id))
            .collect();
        let mut services = self.services.borrow_mut();
        let mut owners = self.owners.borrow_mut();
        let mut removed = 0;
        for id in ids {
            owners.remove(&id);
            if services.remove(&id).is_some() {
                removed += 1;
            }
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    trait GreetingService {
        fn greet(&self) -> &'static str;
    }

    struct HelloService;
    impl GreetingService for HelloService {
        fn greet(&self) -> &'static str {
            "hello"
        }
    }

    struct GreetingKey;
    impl ServiceKey for GreetingKey {
        type Service = dyn GreetingService;
    }

    #[test]
    fn service_key_supports_unsized_trait_object_lookup() {
        let reg = ServiceRegistry::new();
        assert!(!reg.has::<GreetingKey>());
        assert!(reg.get::<GreetingKey>().is_none());

        let svc: Rc<dyn GreetingService> = Rc::new(HelloService);
        reg.provide::<GreetingKey>(svc);
        assert!(reg.has::<GreetingKey>());
        assert_eq!(reg.get::<GreetingKey>().unwrap().greet(), "hello");

        assert!(reg.remove::<GreetingKey>());
        assert!(reg.get::<GreetingKey>().is_none());
    }

    #[gpui_kit::test]
    fn close_guard_registry_registers_checks_discards_and_unregisters(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::cell::Cell;

        struct TestGuard {
            discarded: Rc<Cell<bool>>,
        }
        impl CloseGuard for TestGuard {
            fn check(&self, scope: &CloseGuardScope, _cx: &gpui_kit::App) -> Vec<CloseBlocker> {
                if scope.closing_all || scope.closing_repo_ids.iter().any(|r| r == "repo-1") {
                    vec![CloseBlocker {
                        source_id: "test".to_owned(),
                        message: "1 unsaved draft".to_owned(),
                    }]
                } else {
                    Vec::new()
                }
            }
            fn on_discard(&self, _scope: &CloseGuardScope, _cx: &mut gpui_kit::App) {
                self.discarded.set(true);
            }
        }

        let reg = CloseGuardRegistry::new();
        let discarded = Rc::new(Cell::new(false));
        reg.register(
            "test",
            Rc::new(TestGuard {
                discarded: Rc::clone(&discarded),
            }),
        );
        assert_eq!(reg.len(), 1);

        let scope = CloseGuardScope {
            closing_all: false,
            closing_repo_ids: vec!["repo-1".to_owned()],
            closing_active_tab: true,
        };
        cx.update(|cx| {
            let blockers = reg.check(&scope, cx);
            assert_eq!(blockers.len(), 1);
            assert_eq!(blockers[0].source_id, "test");
            assert_eq!(blockers[0].message, "1 unsaved draft");

            reg.notify_discarded(&scope, cx);
            assert!(discarded.get());
        });

        assert_eq!(reg.unregister_by_owner("test"), 1);
        assert!(reg.is_empty());
    }
}
