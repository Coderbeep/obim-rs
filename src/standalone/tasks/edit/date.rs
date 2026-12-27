//! Match Obim's day-first typing and selection behavior. Keep the existing
//! native shortcut for entering an ISO date (also accepted on paste).
use super::*;
use obim_native_editor::ui::date_input::assistant;

pub(super) fn field(
    kind: Field,
    text: &str,
    dark: Option<bool>,
    w: &mut Window,
    cx: &mut Context<PlainTextEditor>,
) -> PlainTextEditor {
    let date = matches!(kind, Field::Due | Field::From | Field::Through);
    let hint = match kind {
        Field::Title => "Task name",
        Field::Tags => "Tags",
        Field::BlockedBy => "Reason or issue URL",
        Field::Details => "Notes or issue URL",
        Field::Subtask => "Subtask name",
        _ if date => "DD-MM-YYYY",
        _ => "",
    };
    let label = if matches!(kind, Field::Title | Field::Subtask) {
        hint
    } else {
        kind.label()
    };
    let mut field = PlainTextEditor::single_line(text, label, hint, dark, w, cx);
    if date {
        field = field.with_field_assist(assistant());
    } else if kind == Field::Title {
        // Reopening an existing task should not select and replace its title
        // on the first keystroke.
        let _ = field.input.select(text.len(), false);
    }
    field
}

#[cfg(test)]
mod tests {
    use super::assistant;

    #[test]
    fn inserted_separators_track_the_edited_digits_and_explicit_iso_input() {
        let assist = assistant();
        assert_eq!(assist("14", 2), ("14-".into(), 3));
        assert_eq!(assist("14-09", 5), ("14-09-".into(), 6));
        assert_eq!(assist("14-1-2026", 4), ("14-12-026".into(), 4));
        assert_eq!(assist("14-102-026", 5), ("14-10-2026".into(), 6));
        assert_eq!(assist("2026-09-14", 10), ("14-09-2026".into(), 10));
        for (typed, expected) in [
            ("14092026", "14-09-2026"),
            ("14-09-2026", "14-09-2026"),
            ("2004-01-02", "02-01-2004"),
            ("20-04-2026", "20-04-2026"),
            ("31-02-2024", "31-02-2024"),
            ("2025-02-29", "2025-02-29"),
        ] {
            let mut field = String::new();
            for c in typed.chars() {
                field.push(c);
                field = assist(&field, field.len()).0;
            }
            assert_eq!(field, expected);
        }
    }
}
