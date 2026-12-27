use super::{Arc, BTreeSet, Choices, ListPicker, model};

#[test]
fn list_reservations_follow_the_account_and_list_identity() {
    let list = model::List {
        id: "shared-id".into(),
        source_id: "work".into(),
        title: "Projects".into(),
        source_title: "Work".into(),
        writable: true,
    };
    let other_account = model::List {
        source_id: "home".into(),
        source_title: "Home".into(),
        ..list.clone()
    };
    let other_list = model::List {
        id: "other".into(),
        ..list.clone()
    };
    let picker = ListPicker {
        reserved: Arc::new(BTreeSet::from([(list.source_id.clone(), list.id.clone())])),
        choices: Arc::new(Choices {
            lists: vec![list, other_account, other_list],
            sources: Vec::new(),
            default_source_id: None,
        }),
        account: None,
        new_list_title: "Obim".into(),
        generation: Arc::new(()),
    };
    let (detail, enabled) = picker.describe(0, "");
    assert!(!enabled && detail.contains("Work") && detail.contains("another workspace"));
    assert_eq!(picker.describe(1, ""), ("Home".into(), true));
    assert_eq!(picker.describe(2, ""), ("Work".into(), true));
}
