use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use crate::profile::NavigationProfile;

/// Most profiles one registry holds. Handles therefore always fit in `u16`.
pub const MAX_PROFILES: usize = 256;

/// A stable handle to a profile in one registry. Handles follow sorted id order, so they do not depend on the order
/// the profiles were registered in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NavigationProfileId(u16);

/// Why a profile was refused by a registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// A profile with this id is already registered.
    DuplicateId { id: String },
    /// The registry already holds `MAX_PROFILES` profiles.
    TooManyProfiles,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateId { id } => {
                write!(f, "navigation profile {id:?} is already registered")
            }
            Self::TooManyProfiles => write!(
                f,
                "a navigation profile registry holds at most {MAX_PROFILES} profiles"
            ),
        }
    }
}

impl Error for RegistryError {}

/// Collects profiles before the registry is frozen.
#[derive(Clone, Debug, Default)]
pub struct ProfileRegistryBuilder {
    profiles: BTreeMap<String, NavigationProfile>,
}

impl ProfileRegistryBuilder {
    /// Adds a profile. Refuses a duplicate id, and a profile beyond `MAX_PROFILES`.
    pub fn register(&mut self, profile: NavigationProfile) -> Result<(), RegistryError> {
        if self.profiles.contains_key(profile.id()) {
            return Err(RegistryError::DuplicateId {
                id: profile.id().to_owned(),
            });
        }
        if self.profiles.len() >= MAX_PROFILES {
            return Err(RegistryError::TooManyProfiles);
        }
        self.profiles.insert(profile.id().to_owned(), profile);
        Ok(())
    }

    /// Freezes the registry. Handles are assigned in sorted id order.
    pub fn build(self) -> ProfileRegistry {
        ProfileRegistry {
            profiles: self.profiles.into_values().collect(),
        }
    }
}

/// An immutable set of navigation profiles, sorted by id.
#[derive(Clone, Debug, Default)]
pub struct ProfileRegistry {
    profiles: Vec<NavigationProfile>,
}

impl ProfileRegistry {
    pub fn builder() -> ProfileRegistryBuilder {
        ProfileRegistryBuilder::default()
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.profiles
            .binary_search_by(|profile| profile.id().cmp(id))
            .ok()
    }

    pub fn get(&self, id: &str) -> Option<&NavigationProfile> {
        self.position(id).map(|index| &self.profiles[index])
    }

    /// The handle of the profile with this id, if it is registered.
    pub fn handle(&self, id: &str) -> Option<NavigationProfileId> {
        // `index` is below `MAX_PROFILES` because the builder refuses more, so the cast cannot truncate.
        self.position(id)
            .map(|index| NavigationProfileId(index as u16))
    }

    pub fn by_handle(&self, handle: NavigationProfileId) -> Option<&NavigationProfile> {
        self.profiles.get(usize::from(handle.0))
    }

    pub fn len(&self) -> usize {
        self.profiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    /// Iterates over the profiles in id order.
    pub fn iter(&self) -> impl Iterator<Item = &NavigationProfile> {
        self.profiles.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::EvaluatorKind;

    fn profile(id: &str) -> NavigationProfile {
        NavigationProfile::builder(id, EvaluatorKind::Ground)
            .build()
            .unwrap()
    }

    #[test]
    fn refuses_duplicate_profile() {
        let mut builder = ProfileRegistry::builder();
        builder.register(profile("ns:a")).unwrap();
        assert_eq!(
            builder.register(profile("ns:a")),
            Err(RegistryError::DuplicateId {
                id: "ns:a".to_owned()
            })
        );
    }

    #[test]
    fn refuses_the_257th_profile() {
        let mut builder = ProfileRegistry::builder();
        for i in 0..MAX_PROFILES {
            builder.register(profile(&format!("ns:p{i:03}"))).unwrap();
        }
        assert_eq!(
            builder.register(profile("ns:extra")),
            Err(RegistryError::TooManyProfiles)
        );
        assert_eq!(builder.build().len(), MAX_PROFILES);
    }

    #[test]
    fn handles_are_stable_across_registration_order() {
        let mut first = ProfileRegistry::builder();
        for id in ["ns:b", "ns:a", "ns:c"] {
            first.register(profile(id)).unwrap();
        }
        let first = first.build();

        let mut second = ProfileRegistry::builder();
        for id in ["ns:c", "ns:a", "ns:b"] {
            second.register(profile(id)).unwrap();
        }
        let second = second.build();

        for id in ["ns:a", "ns:b", "ns:c"] {
            assert_eq!(first.handle(id), second.handle(id));
        }
        assert_eq!(first.handle("ns:a"), Some(NavigationProfileId(0)));
        assert_eq!(
            first
                .by_handle(NavigationProfileId(2))
                .map(NavigationProfile::id),
            Some("ns:c")
        );
        assert_eq!(first.by_handle(NavigationProfileId(3)), None);
    }

    #[test]
    fn lookup_and_iteration_follow_id_order() {
        let mut builder = ProfileRegistry::builder();
        builder.register(profile("ns:z")).unwrap();
        builder.register(profile("ns:m")).unwrap();
        let registry = builder.build();
        assert_eq!(registry.len(), 2);
        assert!(registry.get("ns:m").is_some());
        assert!(registry.get("ns:q").is_none());
        let ids: Vec<&str> = registry.iter().map(NavigationProfile::id).collect();
        assert_eq!(ids, ["ns:m", "ns:z"]);
    }
}
