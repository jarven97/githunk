//! Headless, GPUI-free plugin service registry contracts shared by both pure
//! provider/protocol crates and UI plugin crates.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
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
///
/// Host-registered core services can be installed with [`Self::provide_protected`]
/// so plugins cannot accidentally overwrite or remove them during activation or
/// deactivation.
#[derive(Default)]
pub struct ServiceRegistry {
    services: RefCell<HashMap<TypeId, Box<dyn Any>>>,
    owners: RefCell<HashMap<TypeId, &'static str>>,
    protected: RefCell<HashSet<TypeId>>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces a host-protected service bound to [`ServiceKey`] `K`.
    ///
    /// Protected keys cannot be overwritten via [`Self::provide`] /
    /// [`Self::provide_owned`] or removed via [`Self::remove`] /
    /// [`Self::remove_by_owner`].
    pub fn provide_protected<K: ServiceKey>(&self, service: Rc<K::Service>) {
        let type_id = TypeId::of::<K>();
        self.services
            .borrow_mut()
            .insert(type_id, Box::new(service));
        self.owners.borrow_mut().remove(&type_id);
        self.protected.borrow_mut().insert(type_id);
    }

    /// Registers or replaces the service bound to [`ServiceKey`] `K`.
    /// Ignored if `K` is protected by the host or already owned by a plugin.
    pub fn provide<K: ServiceKey>(&self, service: Rc<K::Service>) {
        let type_id = TypeId::of::<K>();
        if self.protected.borrow().contains(&type_id) || self.owners.borrow().contains_key(&type_id)
        {
            return;
        }
        self.services
            .borrow_mut()
            .insert(type_id, Box::new(service));
    }

    /// Registers or replaces the service bound to [`ServiceKey`] `K` and
    /// attributes ownership to `owner` so it can be reclaimed on deactivation.
    /// Ignored if `K` is protected by the host or already owned by a different
    /// plugin.
    pub fn provide_owned<K: ServiceKey>(&self, owner: &'static str, service: Rc<K::Service>) {
        let type_id = TypeId::of::<K>();
        if self.protected.borrow().contains(&type_id) {
            return;
        }
        if let Some(&existing_owner) = self.owners.borrow().get(&type_id)
            && existing_owner != owner
        {
            return;
        }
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
        if self.protected.borrow().contains(&type_id) {
            return false;
        }
        self.owners.borrow_mut().remove(&type_id);
        self.services.borrow_mut().remove(&type_id).is_some()
    }

    /// Removes all unprotected services owned by `owner`, returning how many
    /// were dropped.
    pub fn remove_by_owner(&self, owner: &str) -> usize {
        let protected = self.protected.borrow();
        let ids: Vec<TypeId> = self
            .owners
            .borrow()
            .iter()
            .filter_map(|(id, o)| (*o == owner && !protected.contains(id)).then_some(*id))
            .collect();
        drop(protected);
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

    /// Returns a read-only handle exposing only `get` and `has`, preventing
    /// plugins from mutating or removing host/other-plugin services.
    pub fn read_view(self: &Rc<Self>) -> ServiceRegistryView {
        ServiceRegistryView {
            inner: Rc::clone(self),
        }
    }
}

/// Strictly read-only view over a [`ServiceRegistry`].
///
/// Handed to plugins via `PluginReadContext`, `PluginContext`, and registrar
/// accessors so plugins can discover services without mutating, overwriting,
/// or removing entries registered by the host or other plugins.
#[derive(Clone, Default)]
pub struct ServiceRegistryView {
    inner: Rc<ServiceRegistry>,
}

impl ServiceRegistryView {
    pub fn get<K: ServiceKey>(&self) -> Option<Rc<K::Service>> {
        self.inner.get::<K>()
    }

    pub fn has<K: ServiceKey>(&self) -> bool {
        self.inner.has::<K>()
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

    struct OtherService;
    impl GreetingService for OtherService {
        fn greet(&self) -> &'static str {
            "other"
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

    #[test]
    fn protected_service_rejects_plugin_overwrite_and_removal() {
        let reg = ServiceRegistry::new();
        reg.provide_protected::<GreetingKey>(Rc::new(HelloService));
        reg.provide::<GreetingKey>(Rc::new(OtherService));
        reg.provide_owned::<GreetingKey>("rogue", Rc::new(OtherService));
        assert!(!reg.remove::<GreetingKey>());
        assert_eq!(reg.remove_by_owner("rogue"), 0);
        assert_eq!(reg.get::<GreetingKey>().unwrap().greet(), "hello");
    }

    #[test]
    fn owned_service_rejects_cross_owner_overwrite() {
        let reg = ServiceRegistry::new();
        reg.provide_owned::<GreetingKey>("plugin_a", Rc::new(HelloService));
        reg.provide_owned::<GreetingKey>("plugin_b", Rc::new(OtherService));
        assert_eq!(reg.get::<GreetingKey>().unwrap().greet(), "hello");
        assert_eq!(reg.remove_by_owner("plugin_b"), 0);
        assert_eq!(reg.remove_by_owner("plugin_a"), 1);
        assert!(reg.get::<GreetingKey>().is_none());
    }

    #[test]
    fn provide_cannot_clobber_owned_and_read_view_supports_lookup() {
        let reg = Rc::new(ServiceRegistry::new());
        reg.provide_owned::<GreetingKey>("plugin_a", Rc::new(HelloService));
        reg.provide::<GreetingKey>(Rc::new(OtherService));
        assert_eq!(reg.get::<GreetingKey>().unwrap().greet(), "hello");

        let view = reg.read_view();
        assert!(view.has::<GreetingKey>());
        assert_eq!(view.get::<GreetingKey>().unwrap().greet(), "hello");
    }
}
