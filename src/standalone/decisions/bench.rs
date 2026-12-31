//! Live comparison on independent, synthetic examples. No user notes or
//! workspace preferences. Run with scripts/iterate.sh --coordinator kev-bench.
use super::{Action, Status, kev, rank_actions, rank_tags, worker};
use crate::standalone::{Session, selection_actions};
use obim_native_editor::markdown::Markdown;
use serde::Deserialize;
use std::time::Instant;

#[derive(Deserialize)]
struct Example {
    #[serde(rename = "type")]
    kind: String,
    text: String,
    expected: Vec<String>,
    #[serde(default)]
    options: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Rules,
    Direct,
    Assisted,
}

// The original independent yes/no policy, without the editor's rule ranking.
// Use the same worker, eligible action set and vocabulary as the two other paths.
fn direct(
    text: &str,
    questions: impl Iterator<Item = impl AsRef<str>>,
    limit: usize,
) -> Vec<usize> {
    let mut ranked: Vec<_> = kev::scores(text, questions)
        .expect("Kev didn't answer")
        .into_iter()
        .enumerate()
        .filter(|(_, p)| *p >= 0.70)
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.into_iter().take(limit).map(|(i, _)| i).collect()
}

fn predict(e: &Example, choices: &[Action], mode: Mode) -> Vec<String> {
    if e.kind == "tag" {
        if mode == Mode::Direct {
            let questions = e
                .options
                .iter()
                .map(|t| format!("Is {t:?} a relevant topic tag for the content of this note?"));
            return direct(&e.text, questions, 3)
                .into_iter()
                .map(|i| e.options[i].clone())
                .collect();
        }
        rank_tags(&e.text, &e.options, mode == Mode::Assisted)
    } else {
        let actions = if mode == Mode::Direct {
            direct(&e.text, choices.iter().map(|a| a.question()), 2)
                .into_iter()
                .map(|i| choices[i])
                .collect()
        } else {
            rank_actions(&e.text, choices, mode == Mode::Assisted)
        };
        actions.into_iter().map(|a| format!("{a:?}")).collect()
    }
}

fn compare(data: &[Example], kind: &str, mode: Mode) {
    let mut times = Vec::new();
    let mut correct = 0;
    let mut count = 0;
    let mut quiet = 0;
    let mut negatives = 0;
    let (mut relevant, mut offered, mut expected) = (0, 0, 0);
    for e in data.iter().filter(|e| e.kind == kind) {
        count += 1;
        let doc = Markdown::parse(&Session::new("bench".into(), &e.text).snapshot());
        let choices = selection_actions::candidates(&doc, 0..e.text.len(), true, true);
        let mut first = None;
        for _ in 0..3 {
            let started = Instant::now();
            let output = predict(e, &choices, mode);
            times.push(started.elapsed().as_secs_f64() * 1000.);
            assert_ne!(
                kev::status(),
                Status::Unavailable,
                "A fallback would invalidate these timings"
            );
            if let Some(last) = &first {
                assert_eq!(last, &output, "unstable decision");
            }
            first = Some(output);
        }
        let result = first.unwrap();
        if e.expected.is_empty() {
            negatives += 1;
            quiet += usize::from(result.is_empty());
        }
        let hits = result.iter().filter(|v| e.expected.contains(v)).count();
        relevant += hits;
        offered += result.len();
        expected += e.expected.len();
        let ok = if kind == "tag" {
            assert!(result.len() <= 3 && result.iter().all(|t| e.options.contains(t)));
            hits == result.len() && hits == e.expected.len()
        } else {
            result
                .first()
                .map_or_else(|| e.expected.is_empty(), |a| e.expected.contains(a))
        };
        correct += usize::from(ok);
        println!(
            "{kind} {mode:?} #{count}: {result:?} expected {:?} {ok}",
            e.expected
        );
    }
    times.sort_by(f64::total_cmp);
    let at = |pct: usize| times[(times.len() * pct).div_ceil(100) - 1];
    println!(
        "RESULT {kind} {mode:?}: {correct}/{count} correct, quiet {quiet}/{negatives}, median {:.4} ms, p95 {:.4} ms",
        at(50),
        at(95)
    );
    if kind == "tag" {
        println!("TAGS {mode:?}: precision {relevant}/{offered}, recall {relevant}/{expected}");
    }
}

#[test]
#[ignore = "requires Kev installed in Settings → Suggestions"]
fn compare_local_kev() {
    assert!(
        worker::detect(),
        "Install Kev in Settings → Suggestions first"
    );
    let started = Instant::now();
    kev::set_enabled(true);
    kev::configure();
    assert_eq!(kev::status(), Status::Ready);
    println!(
        "STARTUP including first probe {:.2} s",
        started.elapsed().as_secs_f64()
    );
    for (label, cases) in [
        ("Development", include_str!("examples.json")),
        ("Held out", include_str!("holdout.json")),
    ] {
        println!("SAMPLE {label}");
        let data: Vec<Example> = serde_json::from_str(cases).unwrap();
        for kind in ["action", "tag"] {
            for mode in [Mode::Rules, Mode::Direct, Mode::Assisted] {
                compare(&data, kind, mode);
            }
        }
    }
    let output = Some(std::path::PathBuf::from("artifacts/kev"));
    selection_actions::check::live_kev(output.clone());
    crate::standalone::properties::check::live_kev(output);
    assert!(matches!(kev::status(), Status::Answered(_)));
    println!("Passed live selection, task, tag picker, acceptance and Undo.");
    kev::check_recovery();
    println!("Passed fallback, cooldown, offline restart and resumed inference.");
    kev::set_enabled(false);
    kev::configure();
    assert_eq!(kev::status(), Status::Idle);
}

impl Action {
    fn question(self) -> &'static str {
        match self {
            Self::NewTask => {
                "Does this selection describe a specific, unfinished task or commitment?"
            }
            Self::Extract => {
                "Does this passage develop a self-contained topic worth extracting to a separate note?"
            }
            Self::Checklist => {
                "Is this a to-do item or a list of items to check off, one per line?"
            }
            Self::NumberedList => "Are these lines consecutive steps of an ordered procedure?",
            Self::Quote => "Is this a quotation from a source or another speaker?",
            Self::Link => "Is this a named reference or resource suitable as a link label?",
            Self::BulletList => "Are these lines an unordered list of facts or items?",
            Self::InlineMath | Self::Equation => {
                "Is this a mathematical expression suitable for equation formatting?"
            }
        }
    }
}
