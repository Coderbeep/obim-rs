use super::*;
use Action::*;

#[test]
fn local_actions_use_only_the_choices_available_at_the_selection() {
    let choices = &[
        NewTask,
        Checklist,
        Extract,
        Link,
        NumberedList,
        Quote,
        Equation,
    ];
    assert_eq!(
        rank_actions("Send the revised draft by Friday", choices, false),
        [NewTask, Checklist]
    );
    assert_eq!(
        rank_actions("First open the lid\nThen add water", choices, false),
        [NumberedList, Checklist]
    );
    assert_eq!(
        rank_actions("Bread\nApples\nMilk", choices, false),
        [Checklist, NumberedList]
    );
    assert_eq!(rank_actions("E = mc²", choices, false)[0], Equation);
    assert_eq!(
        rank_actions("“A passage from the study.”", choices, false),
        [Quote]
    );
    assert_eq!(rank_actions("Obim Editor", choices, false), [Link]);
    assert_eq!(
        rank_actions("What happens when the dataset changes?", choices, false),
        [Extract]
    );
    assert!(rank_actions("I need to review this.", &[Extract, Link], false).is_empty());
    assert!(rank_actions("\n ", choices, false).is_empty());
}

#[test]
fn tag_matches_keep_workspace_spelling_and_do_not_create_values_from_text() {
    let options = ["sea", "Long-Term", "Café", "TIDES", "biology", "survey"].map(String::from);
    let note = "Our seasonal tides survey. Long term tides at the cafe\u{301}. #unknown";
    assert_eq!(
        rank_tags(note, &options, false),
        ["Long-Term", "TIDES", "Café"]
    );
    assert!(rank_tags("seasonal, long, unknown", &options, false).is_empty());
    assert_eq!(rank_tags("Ｔｉｄｅｓ", &options, false), ["TIDES"]);
    assert!(rank_tags("", &options, false).is_empty());
    assert!(rank_tags("tides", &[], false).is_empty());
}

#[test]
fn matching_tag_is_considered_even_at_the_end_of_a_large_index() {
    let mut options = (0..100).map(|i| format!("label {i}")).collect::<Vec<_>>();
    options.push("Ocean".into());
    assert_eq!(rank_tags("ocean", &options, false), ["Ocean"]);
}
