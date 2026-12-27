//! The field rules are shared by the inline rows and the inspector.
use super::{
    FieldType, Value,
    frontmatter::{self, Property},
};

pub(super) const TYPES: [(FieldType, &str); 6] = [
    (FieldType::List, "List"),
    (FieldType::Date, "Date"),
    (FieldType::DateTime, "Date & time"),
    (FieldType::Number, "Number"),
    (FieldType::Boolean, "Checkbox"),
    (FieldType::Text, "Text"),
];

pub fn type_label(kind: FieldType) -> &'static str {
    TYPES
        .iter()
        .find(|(t, _)| kind == *t)
        .map_or("Custom YAML", |(_, label)| label)
}

pub fn required(key: &str) -> Option<FieldType> {
    match key {
        "tags" => Some(FieldType::List),
        "task-due" => Some(FieldType::Date),
        "task-project" | "task-priority" | "task-blocked-by" => Some(FieldType::Text),
        _ => None,
    }
}

pub fn kind(value: &Value) -> FieldType {
    match value {
        Value::Text(_) => FieldType::Text,
        Value::Number(_) => FieldType::Number,
        Value::Boolean(_) => FieldType::Boolean,
        Value::List(_) => FieldType::List,
        Value::Date(s) if s.len() == 10 => FieldType::Date,
        Value::Date(_) => FieldType::DateTime,
        Value::Null | Value::Unsupported => FieldType::Unsupported,
    }
}

pub fn warning(field: &Property) -> Option<&'static str> {
    let actual = kind(&field.value);
    if actual == FieldType::Unsupported {
        return Some("Edit in YAML");
    }
    if required(&field.key).is_some_and(|ty| actual != ty) {
        return Some(match field.key.as_str() {
            "tags" => "Expected a list",
            "task-due" => "Expected a date",
            _ => "Expected text",
        });
    }
    if field.key == "task-priority"
        && let Value::Text(s) = &field.value
        && input(&field.key, actual, s).is_err()
    {
        return Some("Choose high, medium or low");
    }
    if field.key == "task-blocked-by"
        && let Value::Text(s) = &field.value
        && let Err(error) = input(&field.key, actual, s)
    {
        return Some(error);
    }
    None
}

pub fn normalized(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Task links have their own picker and validation. Keep them out of the
/// generic property controls while leaving the source available in Edit YAML.
pub fn task_managed(key: &str) -> bool {
    matches!(key, "obim-task-id" | "task-depends-on")
}

pub(super) fn header_fields(fields: &[Property]) -> impl Iterator<Item = &Property> {
    fields
        .iter()
        .filter(|field| field.key != "type" && !task_managed(&field.key))
}

pub(super) fn check_task_keys(old: Option<&str>, new: Option<&str>) -> Result<(), &'static str> {
    if old.is_some_and(task_managed) || new.is_some_and(task_managed) {
        return Err("Manage task dependencies in the task editor or use Edit YAML.");
    }
    Ok(())
}

pub fn validate_name(
    fields: &[Property],
    old: Option<&str>,
    key: &str,
) -> Result<(), &'static str> {
    let name = normalized(key);
    if name.is_empty() {
        return Err("Enter a field name.");
    }
    if name == "type" {
        return Err("Set “type” directly in the file’s YAML.");
    }
    check_task_keys(old, Some(&name))?;
    if key.contains(['\r', '\n']) || key.chars().count() > 1024 {
        return Err("Enter a valid field name.");
    }
    if fields
        .iter()
        .any(|f| Some(f.key.as_str()) != old && normalized(&f.key) == name)
    {
        return Err("This field already exists.");
    }
    Ok(())
}

/// The Properties inspector also accepts a legacy single string as one
/// tag. Reading the inspector never changes its spelling or YAML type.
pub fn inspector_tags(value: &Value) -> Option<&[String]> {
    match value {
        Value::Text(tag) => Some(std::slice::from_ref(tag)),
        Value::List(items) => Some(items),
        _ => None,
    }
}

/// Only an explicit Add in the inspector normalizes the tag set. Generic
/// list editing and single-row deletion preserve unrelated authored items.
pub fn add_tag(items: &[String], raw: &str) -> Result<Value, &'static str> {
    if raw.trim().is_empty() {
        return Err("Enter a tag.");
    }
    Ok(Value::List(super::tasks::note::tags(
        items.iter().map(String::as_str).chain(std::iter::once(raw)),
    )))
}

pub fn initial(key: &str, ty: FieldType) -> Value {
    match ty {
        FieldType::List => Value::List(Vec::new()),
        FieldType::Date => Value::Date(chrono::Local::now().format("%Y-%m-%d").to_string()),
        FieldType::DateTime => {
            Value::Date(chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string())
        }
        FieldType::Number => Value::Number(0.),
        FieldType::Boolean => Value::Boolean(false),
        FieldType::Text if key == "task-priority" => Value::Text("medium".into()),
        _ => Value::Text(String::new()),
    }
}

pub fn text(value: &Value) -> String {
    match value {
        Value::Text(s) | Value::Date(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Boolean(b) => b.to_string(),
        Value::List(items) => items.join(", "),
        _ => String::new(),
    }
}

/// A missing conversion requires confirmation before replacing the value.
/// Use the authored spelling of scalars such as 1e3 and TRUE, never the
/// normalized presentation of their numeric or boolean value.
pub fn convert(key: &str, value: &Value, raw: &str, target: FieldType) -> Option<Value> {
    if kind(value) == target || kind(value) == FieldType::Unsupported {
        return None;
    }
    if matches!(value, Value::Text(s) if s.is_empty())
        || matches!(value, Value::List(items) if items.is_empty())
    {
        return Some(initial(key, target));
    }
    let scalar = match value {
        Value::List(items) => {
            return (target == FieldType::Text && items.len() == 1)
                .then(|| Value::Text(items[0].clone()));
        }
        Value::Text(s) => s,
        _ => raw.trim(),
    };
    match target {
        FieldType::Text => Some(Value::Text(scalar.into())),
        FieldType::List => Some(Value::List(vec![scalar.into()])),
        FieldType::Number if matches!(value, Value::Text(_)) => {
            let Value::Number(n) = input(key, target, scalar).ok()? else {
                return None;
            };
            let canonical = if n == 0. {
                "0".into()
            } else if n.abs() < 1e-6 {
                format!("{n:e}")
            } else {
                n.to_string()
            };
            (canonical == scalar).then_some(Value::Number(n))
        }
        FieldType::DateTime if kind(value) == FieldType::Date => {
            Some(Value::Date(format!("{scalar}T00:00:00")))
        }
        _ => None,
    }
}

pub fn input(key: &str, kind: FieldType, text: &str) -> Result<Value, &'static str> {
    let s = text.trim();
    let kind = required(key).unwrap_or(kind);
    Ok(match kind {
        FieldType::Text if key == "task-priority" => {
            let value = s.to_lowercase();
            if !matches!(value.as_str(), "high" | "medium" | "low") {
                return Err("Choose high, medium or low.");
            }
            Value::Text(value)
        }
        FieldType::Text if key == "task-project" => {
            Value::Text(s.split_whitespace().collect::<Vec<_>>().join(" "))
        }
        FieldType::Text if key == "task-blocked-by" => {
            let reason =
                super::tasks::note::blocker(text).map_err(|_| super::tasks::note::BLOCKER_ERROR)?;
            Value::Text(reason.unwrap_or_default())
        }
        FieldType::Text => Value::Text(text.into()),
        FieldType::Date | FieldType::DateTime => {
            if !frontmatter::is_timestamp(s) || (kind == FieldType::Date) != (s.len() == 10) {
                return Err(if kind == FieldType::Date {
                    "Use a valid date in YYYY-MM-DD format."
                } else {
                    "Include a valid date and time, for example 2026-08-31T12:00:00."
                });
            }
            Value::Date(s.into())
        }
        FieldType::Number => Value::Number(
            s.parse::<f64>()
                .ok()
                .filter(|n| {
                    n.is_finite() && (n.fract() != 0.0 || n.abs() <= 9_007_199_254_740_991.0)
                })
                .ok_or("Enter a valid number.")?,
        ),
        FieldType::Boolean => Value::Boolean(s.parse().map_err(|_| "Choose true or false.")?),
        FieldType::List => return Err("Edit one list item at a time."),
        FieldType::Unsupported => return Err("Use Edit YAML for this field."),
    })
}

/// Items are atomic, including commas and brackets. Do not normalize other
/// authored items or rewrite an unchanged value on focus loss.
pub fn list_change(
    items: &[String],
    index: Option<usize>,
    raw: &str,
) -> Result<Value, &'static str> {
    let mut next = items.to_vec();
    let value = raw.trim();
    if let Some(i) = index {
        let old = items.get(i).ok_or("This item has changed.")?;
        if !raw.is_empty() && old == raw {
            return Ok(Value::List(next));
        }
        if value.is_empty() {
            next.remove(i);
            return Ok(Value::List(next));
        }
    }
    if !value.is_empty() {
        let name = normalized(value);
        if items
            .iter()
            .enumerate()
            .any(|(i, s)| Some(i) != index && normalized(s) == name)
        {
            return Err("This item is already in the list.");
        }
        if let Some(i) = index {
            next[i] = value.into();
        } else {
            next.push(value.into());
        }
    }
    Ok(Value::List(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_link_keys_are_reserved_for_all_property_mutations() {
        let parsed = frontmatter::parse(
            "---\ntype: task\nobim-task-id: own\ntask-blocked-by: Review\ntask-depends-on: [other]\ntask-id: mine\n---\n",
        );
        assert_eq!(
            header_fields(&parsed.fields)
                .map(|field| field.key.as_str())
                .collect::<Vec<_>>(),
            ["task-blocked-by", "task-id"]
        );
        for key in ["obim-task-id", "task-depends-on"] {
            assert!(validate_name(&[], None, key).is_err());
            assert!(validate_name(&[], None, &format!(" {} ", key.to_uppercase())).is_err());
            assert!(validate_name(&[], Some(key), "custom").is_err());
            assert!(check_task_keys(None, Some(key)).is_err());
            assert!(check_task_keys(Some(key), Some(key)).is_err());
            assert!(check_task_keys(Some(key), None).is_err());
            assert!(check_task_keys(Some("custom"), Some(key)).is_err());
            assert!(check_task_keys(Some(key), Some("custom")).is_err());
        }
        assert!(check_task_keys(Some("task-id"), Some("task-link")).is_ok());
    }

    #[test]
    fn typed_values_round_trip_and_builtins_validate() {
        for value in [
            Value::Boolean(true),
            Value::Text("2026-03-01".into()),
            Value::Number(-2.25),
            Value::Date("2026-03-01".into()),
            Value::Date("2026-03-01T10:00:00Z".into()),
        ] {
            assert_eq!(input("field", kind(&value), &text(&value)).unwrap(), value);
        }
        assert!(input("task-due", FieldType::Date, "2026-02-29").is_err());
        assert!(input("task-priority", FieldType::Text, "urgent").is_err());
        assert_eq!(required("task-blocked-by"), Some(FieldType::Text));
        assert!(input("task-blocked-by", FieldType::Text, "two\nlines").is_err());
        assert!(input("task-blocked-by", FieldType::Text, &"x".repeat(501)).is_err());
        assert!(input("when", FieldType::DateTime, "2024-01-01T23:60:00").is_err());
        assert!(input("field", FieldType::Number, "NaN").is_err());
        assert!(input("field", FieldType::Number, "9007199254740992").is_err());
        assert_eq!(
            input("task-project", FieldType::Text, "  Ice   cream  ").unwrap(),
            Value::Text("Ice cream".into())
        );
    }

    #[test]
    fn list_edits_preserve_unrelated_values_and_reject_duplicates() {
        let a = vec!["one, two".into(), " café ".into()];
        assert_eq!(
            list_change(&a, Some(0), " [three] ").unwrap(),
            Value::List(vec!["[three]".into(), " café ".into()])
        );
        assert_eq!(
            list_change(&a, Some(0), "").unwrap(),
            Value::List(vec![" café ".into()])
        );
        assert!(list_change(&a, None, " CAFÉ ").is_err());
        assert_eq!(
            list_change(&[], None, "one, two").unwrap(),
            Value::List(vec!["one, two".into()])
        );
    }

    #[test]
    fn quick_tags_normalize_only_on_add_and_preserve_the_first_spelling() {
        let items = ["  Star   map ", "STAR map", "red", ""].map(str::to_owned);
        assert_eq!(
            add_tag(&items, "  Red ").unwrap(),
            Value::List(vec!["Star map".into(), "red".into()])
        );
        assert!(add_tag(&items, "   ").is_err());
        assert_eq!(
            inspector_tags(&Value::Text("One".into())),
            Some(["One".to_owned()].as_slice())
        );
        for value in [Value::Null, Value::Boolean(false), Value::Unsupported] {
            assert!(inspector_tags(&value).is_none());
        }
    }

    #[test]
    fn every_supported_conversion_round_trips_or_requires_confirmation() {
        use FieldType::*;
        let cases: [(&str, &[FieldType]); 6] = [
            ("\"42\"", &[Number, List]),
            ("1e3", &[Text, List]),
            ("true", &[Text, List]),
            ("[\"42\"]", &[Text]),
            ("2026-07-31", &[Text, List, DateTime]),
            ("2026-07-31T12:34:56Z", &[Text, List]),
        ];
        for (raw, targets) in cases {
            let source = format!("---\nvalue: {raw} # keep\n---\nBody");
            let parsed = frontmatter::parse(&source);
            let value = &parsed.fields[0].value;
            for (target, _) in TYPES {
                let result = convert("value", value, raw, target);
                assert_eq!(
                    result.is_some(),
                    targets.contains(&target),
                    "{raw} to {target:?}"
                );
                if let Some(result) = result {
                    let output =
                        frontmatter::edit(&source, Some("value"), Some(("value", result.clone())))
                            .unwrap();
                    assert!(output.ends_with(" # keep\n---\nBody"));
                    assert_eq!(frontmatter::parse(&output).fields[0].value, result);
                    assert_eq!(kind(&result), target);
                }
            }
        }
        for empty in [Value::Text(String::new()), Value::List(vec![])] {
            for (target, _) in TYPES {
                if target != kind(&empty) {
                    let result = convert("value", &empty, "", target).unwrap();
                    assert_eq!(kind(&result), target);
                }
            }
        }
    }

    #[test]
    fn conversions_keep_information_or_require_a_reset() {
        use FieldType::*;
        let number = Value::Number(1000.);
        assert_eq!(
            convert("n", &number, "1e3", Text),
            Some(Value::Text("1e3".into()))
        );
        assert_eq!(
            convert("n", &number, "1e3", List),
            Some(Value::List(vec!["1e3".into()]))
        );
        for s in ["42.0", "042", "-0", "1e3", "9007199254740993", " 42"] {
            assert_eq!(convert("n", &Value::Text(s.into()), s, Number), None);
        }
        assert_eq!(
            convert("n", &Value::Text("42".into()), "", Number),
            Some(Value::Number(42.))
        );
        assert_eq!(convert("n", &Value::Text("true".into()), "", Boolean), None);
        assert_eq!(
            convert("n", &Value::List(vec!["a".into(), "b".into()]), "", Text),
            None
        );
        assert_eq!(
            convert("n", &Value::List(vec!["a".into()]), "", Text),
            Some(Value::Text("a".into()))
        );
        assert_eq!(
            convert("n", &Value::Text("".into()), "", Boolean),
            Some(Value::Boolean(false))
        );
        assert_eq!(
            convert(
                "n",
                &Value::Date("2024-02-29".into()),
                "2024-02-29",
                DateTime
            ),
            Some(Value::Date("2024-02-29T00:00:00".into()))
        );
    }
}
