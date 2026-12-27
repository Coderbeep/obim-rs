//! Render in a short-lived copy of this executable. A pathological template
//! cannot block GPUI or keep an uninterruptible regex running in the editor.
mod bridge;

use serde_json::Value;
use std::io::{self, Read, Write};
use std::path::Path;

const MAX_REQUEST: usize = 6 * 1024 * 1024;
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const FAILED: &str = "Couldn’t render the template. Check its size and syntax.";

pub(super) fn template_title(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let suffix = ".knap.md";
    let (stem, end) = name.split_at_checked(name.len().checked_sub(suffix.len())?)?;
    (!stem.trim().is_empty() && !stem.starts_with('.') && end.eq_ignore_ascii_case(suffix))
        .then_some(stem)
}

pub(super) fn is_template(path: &Path) -> bool {
    template_title(path).is_some()
}

pub(super) fn worker() {
    let mut request = Vec::new();
    if io::stdin()
        .take(MAX_REQUEST as u64 + 1)
        .read_to_end(&mut request)
        .is_ok()
        && request.len() <= MAX_REQUEST
        && let Some(result) = bridge::evaluate(&request)
    {
        let _ = io::stdout().write_all(result.as_bytes());
    }
}

#[cfg(not(test))]
fn isolated(input: Vec<u8>) -> Result<String, String> {
    use std::{
        process::{Command, Stdio},
        sync::mpsc,
        thread,
        time::Duration,
    };

    let mut child = Command::new(std::env::current_exe().map_err(|_| FAILED)?)
        .arg("--render-knap")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let mut writer = child.stdin.take().unwrap();
    let reader = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    // Bound the *whole* exchange, including a full pipe. Reap the child on
    // every exit, even if the request was superseded while rendering.
    let transfer = thread::Builder::new()
        .name("Knap I/O".into())
        .spawn(move || {
            let mut output = String::new();
            let sent = writer.write_all(&input);
            drop(writer);
            if sent.is_ok()
                && reader
                    .take(MAX_RESPONSE as u64 + 1)
                    .read_to_string(&mut output)
                    .is_ok()
                && output.len() <= MAX_RESPONSE
            {
                let _ = tx.send(output);
            }
        });
    let result = rx.recv_timeout(Duration::from_secs(2));
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait();
    if let Ok(transfer) = transfer {
        let _ = transfer.join();
    }
    match result {
        Ok(text) if status.is_ok_and(|s| s.success()) => Ok(text),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(
            "Rendering took longer than two seconds. Simplify the template or use less data."
                .into(),
        ),
        _ => Err(FAILED.into()),
    }
}

pub(super) fn render(template: &str, variables: &Value) -> Result<String, String> {
    #[derive(serde::Serialize)]
    struct Request<'a> {
        template: &'a str,
        variables: &'a Value,
    }
    #[derive(serde::Deserialize)]
    struct Response {
        output: Option<String>,
        error: Option<String>,
    }
    let input = serde_json::to_vec(&Request {
        template,
        variables,
    })
    .map_err(|_| FAILED)?;
    if input.len() > MAX_REQUEST || template.len() > 256 * 1024 {
        return Err("Use a smaller template or selection.".into());
    }
    #[cfg(not(test))]
    let text = isolated(input)?;
    // The test executable runs the Rust harness, not the app's argument parser.
    #[cfg(test)]
    let text = bridge::evaluate(&input).ok_or(FAILED)?;
    let response: Response = serde_json::from_str(&text).map_err(|_| FAILED)?;
    if let Some(error) = response.error {
        return Err(error);
    }
    let output = response.output.ok_or(FAILED)?;
    if output.trim().is_empty() {
        return Err("The result is empty. Check the template’s variables and conditions.".into());
    }
    if output.contains('\0') {
        return Err("The result contains a NUL character.".into());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn knap_template_renders_real_filters_conditions_loops_and_unicode_without_reinterpreting_data()
    {
        let data = json!({"title": " 🌌 ", "tags": ["sky", "{{ title }}"], "show": true});
        let src = "# {{ title | trim }}\n{% if show %}{% for tag in tags %}* {{ tag }}\n{% endfor %}{% endif %}";
        // Knap trims the last loop iteration even with trimOutput disabled.
        assert_eq!(render(src, &data).unwrap(), "# 🌌\n* sky\n* {{ title }}");
        assert_eq!(render(" \n{{ title | trim }}\n", &data).unwrap(), " \n🌌\n");
        assert_eq!(
            render(
                "{{ date | date:\"MMMM D, YYYY\" }}",
                &json!({"date":"2026-03-19"})
            )
            .unwrap(),
            "March 19, 2026"
        );
        let text = "'); throw Error(2); //";
        assert_eq!(
            render("{{ selection }}", &json!({"selection":text})).unwrap(),
            text
        );
    }

    #[test]
    fn knap_template_refuses_invalid_empty_and_oversized_results() {
        for t in ["{% if show %}text", "Hello {{ title | nonexistent }}"] {
            assert!(
                render(t, &json!({"title":"OK"}))
                    .unwrap_err()
                    .contains("Line ")
            );
        }
        assert!(render("{{ missing }}", &json!({})).is_err());
        assert!(render("a\0b", &json!({})).is_err());
        assert!(render(&"a".repeat(262145), &json!({})).is_err());
        assert!(
            render(
                "{% for item in items %}{{ item }}{% endfor %}",
                &json!({"items":vec!["x".repeat(4096); 130]})
            )
            .is_err()
        );
    }
}
