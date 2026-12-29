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
