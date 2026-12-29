//! Local Kev System One endpoint. Use one independent yes/no question per
//! candidate so several (or none) can be appropriate at the same time.
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    sync::Mutex,
};

const ENDPOINT: &str = "http://127.0.0.1:8009/v1/systemone";
const MAX_RESPONSE: usize = 32 * 1024;
const MIN_PROBABILITY: f64 = 0.7;

// Share one inference slot across windows. Remember only whether the last
// request succeeded, never the state, questions or response.
static LAST_REQUEST: Mutex<Option<bool>> = Mutex::new(None);

pub(in crate::standalone) fn last_response() -> Option<bool> {
    *LAST_REQUEST.try_lock().ok()?
}

pub(super) fn rank(
    text: &str,
    questions: impl Iterator<Item = impl AsRef<str>>,
    limit: usize,
) -> Option<Vec<usize>> {
    // Don't queue stale selections behind slow inference or occupy the
    // executor with overlapping requests. Local rules remain available.
    let mut last = LAST_REQUEST.try_lock().ok()?;
    let request = request(text, questions);
    let count = request["questions"].as_object()?.len();
    if count == 0 {
        return Some(Vec::new());
    }
    let result = post(ENDPOINT, &serde_json::to_vec(&request).ok()?)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .and_then(|response| picks(&response, count, limit));
    *last = Some(result.is_some());
    result
}

fn request(text: &str, questions: impl Iterator<Item = impl AsRef<str>>) -> Value {
    let questions: serde_json::Map<_, _> = questions
        .enumerate()
        .map(|(i, q)| {
            (
                format!("q{i}"),
                json!({"type": "noul", "instructions": q.as_ref()}),
            )
        })
        .collect();
    json!({
        "model": "kev-latest",
        "state": text.chars().take(12_000).collect::<String>(),
        "questions": questions
    })
}

// A valid all-negative result is deliberate abstention. Fail closed to local
// matching for incomplete or invalid answers. Never interpret returned text.
fn picks(response: &Value, count: usize, limit: usize) -> Option<Vec<usize>> {
    let answers = response.get("answers")?.as_object()?;
    if answers.len() != count {
        return None;
    }
    let mut scores = Vec::new();
    for i in 0..count {
        let p = answers.get(&format!("q{i}"))?.get("noul")?.as_f64()?;
        if !(0.0..=1.0).contains(&p) {
            return None;
        }
        if p >= MIN_PROBABILITY {
            scores.push((i, p));
        }
    }
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    Some(scores.into_iter().take(limit).map(|(i, _)| i).collect())
}

// Send user content only over stdin to the system HTTP client. Ignore curlrc,
// proxy settings and redirects. A failed transfer never yields a partial vote.
fn post(endpoint: &str, request: &[u8]) -> io::Result<Vec<u8>> {
    let mut child = Command::new("/usr/bin/curl")
        .env_clear()
        .args([
            "--disable",
            "--silent",
            "--noproxy",
            "*",
            "--proto",
            "=http",
            "--connect-timeout",
            "0.5",
            "--max-time",
            "4",
            "--max-filesize",
            &MAX_RESPONSE.to_string(),
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            "--write-out",
            "%{http_code}",
            endpoint,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut response = Vec::new();
    let sent = child.stdin.take().unwrap().write_all(request);
    let transfer = sent.and_then(|_| {
        child
            .stdout
            .take()
            .unwrap()
            .take(MAX_RESPONSE as u64 + 4)
            .read_to_end(&mut response)
    });
    let status = child.wait()?;
    transfer?;
    if !status.success() || response.len() > MAX_RESPONSE + 3 || !response.ends_with(b"200") {
        return Err(io::Error::other("Local decision request failed"));
    }
    response.truncate(response.len() - 3);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        time::Duration,
    };

    #[test]
    fn only_score_known_question_ids_and_allow_abstention() {
        let answers = json!({"answers": {"q0": {"noul": 0.1}, "q1": {"noul": 0.23}}});
        assert_eq!(picks(&answers, 2, 2), Some(vec![]));
        for invalid in [
            json!({"q0": {"noul": 0.99}}),
            json!({"q0": {"noul": 0.9}, "invented": {"noul": 1.0}}),
            json!({"q0": {"noul": 0.9}, "q1": {"noul": -0.5}}),
            json!({"q0": {"noul": 0.9}, "q1": {"choice": "new tag"}}),
        ] {
            assert_eq!(picks(&json!({"answers": invalid}), 2, 2), None);
        }
    }

    #[test]
    fn local_system_one_request_and_response() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = format!("http://{}/v1/systemone", server.local_addr().unwrap());
        let client = std::thread::spawn(move || {
            let body = request("Review the café notes", ["Task?", "Notes?"].into_iter());
            post(&endpoint, &serde_json::to_vec(&body).unwrap()).unwrap()
        });
        server.set_nonblocking(true).unwrap();
        let start = std::time::Instant::now();
        let mut socket = loop {
            match server.accept() {
                Ok((socket, _)) => break socket,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    assert!(!client.is_finished() && start.elapsed() < Duration::from_secs(5));
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("Fixture connection failed: {e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&socket);
        let mut lines = reader.by_ref().lines().map(Result::unwrap);
        assert!(
            lines
                .next()
                .unwrap()
                .starts_with("POST /v1/systemone HTTP/")
        );
        let headers: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
        let len = headers
            .iter()
            .find_map(|s| s.strip_prefix("Content-Length: "))
            .unwrap();
        let mut bytes = vec![0; len.parse().unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        let request: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(request["state"], "Review the café notes");
        assert_eq!(
            request["questions"]["q1"],
            json!({"type": "noul", "instructions": "Notes?"})
        );
        let body = json!({"answers":{"q0":{"noul":0.76},"q1":{"noul":0.91}}}).to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let result = serde_json::from_slice(&client.join().unwrap()).unwrap();
        assert_eq!(picks(&result, 2, 1), Some(vec![1]));
    }
}
