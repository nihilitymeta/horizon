//! A client keeps at most 4096 holders' attachment maps from one server, and warns once per
//! connection when a new holder is refused.
use super::admits_holder;
use horizon_mod_runtime::attachments::Holder;
use std::collections::HashMap;

#[test]
fn a_client_keeps_at_most_4096_holders_and_warns_once_per_connection() {
    let mut maps: HashMap<Holder, ()> = (0..4095).map(|i| (Holder::Entity(i), ())).collect();
    let mut warned = false;
    assert!(admits_holder(&maps, Holder::Entity(4095), &mut warned));
    maps.insert(Holder::Entity(4095), ());
    assert!(!warned);
    assert!(
        admits_holder(&maps, Holder::Entity(7), &mut warned),
        "a known holder still applies"
    );
    assert!(!admits_holder(&maps, Holder::Entity(4096), &mut warned));
    assert!(warned);
    assert!(!admits_holder(&maps, Holder::Entity(4097), &mut warned));
    assert!(
        admits_holder(&maps, Holder::Entity(9), &mut warned),
        "a known holder still applies"
    );
    assert_eq!(maps.len(), 4096);
}
