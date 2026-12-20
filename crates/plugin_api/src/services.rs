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

/// Strongly-typed optional service container keyed by [`ServiceKey`].
///
/// Internally stores a boxed `Rc<K::Service>` so even unsized trait objects
/// (`type Service = dyn ForgeContextProvider`) are stored and retrieved with
/// guaranteed compile-time type agreement.
#[derive(Default)]
pub struct ServiceRegistry {
    services: RefCell<HashMap<TypeId, Box<dyn Any>>>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces the service bound to [`ServiceKey`] `K`.
    pub fn provide<K: ServiceKey>(&self, service: Rc<K::Service>) {
        self.services
            .borrow_mut()
            .insert(TypeId::of::<K>(), Box::new(service));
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
        self.services
            .borrow_mut()
            .remove(&TypeId::of::<K>())
            .is_some()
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
