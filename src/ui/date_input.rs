//! Civil date input shared by task and event forms. Storage stays ISO.
use super::date_picker::valid;
use chrono::NaiveDate;
use std::cell::Cell;

fn iso(value: &str) -> Option<NaiveDate> {
    (value.len() == 10 && value.as_bytes()[4] == b'-' && value.as_bytes()[7] == b'-')
        .then(|| value.parse().ok())
        .flatten()
}

// Keep the Markdown parser ISO-only. In the editor, accept both the app's
// day-first display and previously supported ISO text, including pasted dates.
pub fn display_date(date: NaiveDate) -> String {
    date.format("%d-%m-%Y").to_string()
}

pub fn input_date(value: &str) -> Option<NaiveDate> {
    let parse = |pattern| NaiveDate::parse_from_str(value, pattern).ok();
    let date = match value.as_bytes() {
        [_, _, b'-', _, _, b'-', _, _, _, _] => parse("%d-%m-%Y"),
        digits if digits.len() == 8 && digits.iter().all(u8::is_ascii_digit) => parse("%d%m%Y"),
        _ => iso(value),
    };
    date.filter(valid)
}

pub fn assistant() -> impl Fn(&str, usize) -> (String, usize) {
    // When the user types a separator after four digits, distinguish
    // "2024-" from typing the second separator of "20-04-".
    let explicit_day = Cell::new(true);
    move |value, caret| {
        if let Some(date) = iso(value).filter(valid) {
            let display = display_date(date);
            return (display, 10);
        }
        let bytes = value.as_bytes();
        if bytes.get(4) == Some(&b'-') && bytes[..4].iter().all(u8::is_ascii_digit) {
            // Keep a partial or invalid ISO value intact while editing.
            return (value.to_owned(), caret);
        }
        if value.len() <= 2 {
            explicit_day.set(false);
        } else if value.len() == 4 && value.ends_with("--") {
            explicit_day.set(true);
        } else if value.len() == 7
            && caret == 7
            && value.ends_with("--")
            && !explicit_day.get()
            && bytes[2] == b'-'
            && bytes[..2]
                .iter()
                .chain(&bytes[3..5])
                .all(u8::is_ascii_digit)
        {
            return (format!("{}{}-", &value[..2], &value[3..5]), 5);
        }
        let mut result = String::with_capacity(10);
        let mut next = 0;
        for (i, (at, digit)) in value
            .bytes()
            .enumerate()
            .filter(|(_, c)| c.is_ascii_digit())
            .take(8)
            .enumerate()
        {
            result.push(digit as char);
            if i == 1 || i == 3 {
                result.push('-');
            }
            if at < caret {
                next = result.len();
            }
        }
        (result, next)
    }
}
