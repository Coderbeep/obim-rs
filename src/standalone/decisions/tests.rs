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
        BulletList,
        Quote,
        Equation,
    ];
    assert_eq!(
        rank_actions("Send the revised draft by Friday", choices, false),
        [NewTask, Checklist]
    );
    assert_eq!(
        rank_actions("First open the lid\nThen add water", choices, false),
        [NumberedList]
    );
    assert_eq!(
        rank_actions("Bread\nApples\nMilk", choices, false),
        [Checklist]
    );
    assert_eq!(rank_actions("E = mc²", choices, false)[0], Equation);
    assert_eq!(
        rank_actions("x_{k+1} = x_k + Δ", choices, false),
        [Equation]
    );
    assert!(rank_actions("x = { y: 1 }", choices, false).is_empty());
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

#[test]
fn abstain_on_fragments_completed_tasks_urls_and_code() {
    let choices = &[
        NewTask,
        Checklist,
        Extract,
        Link,
        NumberedList,
        BulletList,
        Quote,
        Equation,
    ];
    for note in [
        "3 pm",
        "the",
        "See you soon.",
        "It was raining all day yesterday.",
        "I sent the budget yesterday.",
        "Please do not call the office.",
        "https://example.test/download?token=redacted",
        "x == y",
        "let x = 5;",
        "status=active",
        "No need to send that report anymore.",
        "✓",
        "v2.0.4",
    ] {
        assert!(rank_actions(note, choices, false).is_empty(), "{note}");
    }
    assert_eq!(
        rank_actions("Could you send the draft?", choices, false),
        [NewTask, Checklist]
    );
    assert_eq!(rank_actions("Alan Turing", choices, false), [Link]);
    assert_eq!(
        rank_actions("book the hotel", &[Checklist], false),
        [Checklist]
    );
    assert_eq!(rank_actions("α² + β² = γ²", choices, false), [Equation]);
}

#[test]
fn avoid_collisions_between_unrelated_terms_and_technical_tags() {
    let options = ["C", "C++", "C#", "data-science", "research"].map(String::from);
    assert_eq!(
        rank_tags(
            "I use C++ for data and physics for science.",
            &options,
            false
        ),
        ["C++"]
    );
    assert_eq!(
        rank_tags("Data science with C# and #research.", &options, false),
        ["data-science", "C#", "research"]
    );
    assert_eq!(
        rank_tags("A single word data unrelated to science.", &options, false),
        Vec::<String>::new()
    );
}

#[test]
fn bound_long_context_without_splitting_unicode() {
    let text = format!("Heading {} next steps", "🪸".repeat(4_000));
    let context = topic_excerpt(&text);
    assert!(context.starts_with("Heading ") && context.ends_with("next steps"));
    assert!(context.len() <= 5_128);
    assert_eq!(topic_excerpt("Short"), "Short");
}
