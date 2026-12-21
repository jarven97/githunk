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
}
