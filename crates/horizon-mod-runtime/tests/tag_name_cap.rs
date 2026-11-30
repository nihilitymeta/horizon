//! The process-wide tag-name table is capped: a flood of well-formed tag ids cannot grow it past
//! 65,536 names. Its own binary, so no other test shares the table.
use horizon_core::identifier::Identifier;
use horizon_mod_runtime::registry_keys::{tag_slot, with_tag_name};

const CAP: u32 = 65_536;

#[test]
fn tag_names_stop_at_the_cap_and_refuse_without_a_new_slot() {
    let retained = Identifier::parse("test:minted_before_the_flood").unwrap();
    let retained_slot = tag_slot(&retained).expect("a name before the flood gets a slot");

    let mut slots = Vec::new();
    for i in 0..70_000u32 {
        let id = Identifier::parse(&format!("flood:tag_{i}")).unwrap();
        slots.push(tag_slot(&id));
    }

    let granted: Vec<u32> = slots.iter().flatten().copied().collect();
    assert!(
        granted.iter().all(|&slot| slot < CAP),
        "a slot past the cap was handed out: max {:?}",
        granted.iter().max()
    );
    assert!(granted.len() <= CAP as usize);
    assert!(
        slots.last().unwrap().is_none(),
        "a name past the cap got a slot"
    );

    // Refused names stay refused on every later call, without panicking or minting.
    let late = Identifier::parse("flood:tag_69999").unwrap();
    assert_eq!(tag_slot(&late), None);
    assert_eq!(tag_slot(&late), None);

    // Names minted before the cap keep their slot and their spelling.
    assert_eq!(tag_slot(&retained), Some(retained_slot));
    assert!(with_tag_name(retained_slot, |name| {
        name == Some("test:minted_before_the_flood")
    }));
    let first_flood = slots[0].expect("the first flood name is under the cap");
    assert!(with_tag_name(first_flood, |name| name == Some("flood:tag_0")));

    // No slot exists at or past the cap.
    assert!(with_tag_name(CAP, |name| name.is_none()));
}
