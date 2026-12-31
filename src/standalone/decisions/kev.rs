//! Both the private worker and a manually started local server answer the same
//! bounded set of System One questions. No completion text enters the editor.
use super::worker::{self, Worker};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const ENDPOINT: &str = "http://127.0.0.1:8009/v1/systemone";
pub(super) const MAX_RESPONSE: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::standalone) enum Status {
    Idle,
    Starting,
    Ready,
    Answered(u64),
    Unavailable,
}

// Never block the UI while warming, shutting down or answering a request.
// In-flight requests own the sole worker slot. A newer request can use rules.
static STATUS: Mutex<Status> = Mutex::new(Status::Idle);
static ENABLED: AtomicBool = AtomicBool::new(false);
static CLIENT: Mutex<Client> = Mutex::new(Client {
    worker: None,
    retry: None,
});

struct Client {
    worker: Option<Worker>,
    retry: Option<Instant>,
}

pub(in crate::standalone) fn status() -> Status {
    *STATUS.lock().unwrap()
}

pub(super) fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Release);
    *STATUS.lock().unwrap() = if enabled && worker::installed() {
        Status::Starting
    } else {
        Status::Idle
    };
}

// Serialize the switch with scoring and process recovery. A newly tested
// worker can serve the very first request without another cold start.
pub(super) fn replace(runtime: Option<super::storage::Runtime>, ready: Option<Worker>) {
    let mut client = CLIENT.lock().unwrap();
    ENABLED.store(false, Ordering::Release);
    client.worker = ready;
    client.retry = None;
    worker::set(runtime);
    *STATUS.lock().unwrap() = Status::Idle;
}

pub(super) fn restart() {
    CLIENT.lock().unwrap().worker = None;
    configure();
}

pub(super) fn configure() {
    let mut client = CLIENT.lock().unwrap();
    client.retry = None;
    if ENABLED.load(Ordering::Acquire) && worker::installed() {
        if client.worker.is_none() {
            client.worker = Worker::start().ok();
        }
        *STATUS.lock().unwrap() = if client.worker.is_some() {
            Status::Ready
        } else {
            Status::Unavailable
        };
    }
    if !ENABLED.load(Ordering::Acquire) {
        client.worker = None;
        *STATUS.lock().unwrap() = Status::Idle;
    }
}

pub(super) fn scores(
    text: &str,
    questions: impl Iterator<Item = impl AsRef<str>>,
) -> Option<Vec<f64>> {
    if !ENABLED.load(Ordering::Acquire) {
        return None;
    }
    let mut client = CLIENT.try_lock().ok()?;
    if !ENABLED.load(Ordering::Acquire) || client.retry.is_some_and(|until| Instant::now() < until)
    {
        return None;
    }
    if worker::installed() && client.worker.is_none() {
        // After a broken pipe or timeout, attempt one clean restart on
        // subsequent use. Use rules now and never replay a stale request.
        if client.retry.take().is_some() {
            *STATUS.lock().unwrap() = Status::Starting;
            if std::thread::Builder::new()
                .name("kev-restart".into())
                .spawn(configure)
                .is_err()
            {
                *STATUS.lock().unwrap() = Status::Unavailable;
            }
        }
        return None;
    }
    let request = request(text, questions);
    let count = request["questions"].as_object()?.len();
    if count == 0 {
        return Some(vec![]);
    }
    let data = serde_json::to_vec(&request).ok()?;
    let started = Instant::now();
    let raw = if worker::installed() {
        // Never send text to another process on port 8009 if the private
        // worker is still starting or failed. A timeout invalidates the pipe.
        let answer = client.worker.as_mut()?.answer(&data);
        if answer.is_err() {
            client.worker = None;
        }
        answer
    } else {
        post(ENDPOINT, &data)
    };
    #[cfg(test)]
    if let Err(e) = &raw {
        eprintln!("Kev transport {:?} after {:?}", e.kind(), started.elapsed());
    }
    let result = raw
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .and_then(|response| probabilities(&response, count));
    let elapsed = started.elapsed();
    if !ENABLED.load(Ordering::Acquire) {
        return None;
    }
    *STATUS.lock().unwrap() = if result.is_some() {
        client.retry = None;
        Status::Answered(elapsed.as_millis() as u64)
    } else {
        client.retry = Some(Instant::now() + Duration::from_secs(5));
        Status::Unavailable
    };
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

// An all-negative answer is valid. An incomplete or malformed answer isn't.
fn probabilities(response: &Value, count: usize) -> Option<Vec<f64>> {
    let answers = response.get("answers")?.as_object()?;
    if answers.len() != count || response.get("truncated") == Some(&Value::Bool(true)) {
        return None;
    }
    (0..count)
        .map(|i| {
            let answer = answers.get(&format!("q{i}"))?;
            if answer.get("type").is_some_and(|ty| ty != "noul") {
                return None;
            }
            let p = answer.get("noul")?.as_f64()?;
            (0.0..=1.0).contains(&p).then_some(p)
        })
        .collect()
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
            "0.15",
            "--max-time",
            "0.9",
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

// The opt-in live benchmark deliberately disconnects its own worker after
// timing. Simulate elapsed backoff rather than sleeping through the cooldown.
#[cfg(test)]
pub(super) fn check_recovery() {
    CLIENT.lock().unwrap().worker.as_ref().unwrap().disconnect();
    let options = ["tea".to_owned(), "pottery".to_owned()];
    let rank = || {
        super::rank_tags(
            "I had tea while throwing bowls on the wheel.",
            &options,
            true,
        )
    };
    assert_eq!(rank(), ["tea"]);
    assert_eq!(status(), Status::Unavailable);
    assert_eq!(rank(), ["tea"]);
    let mut client = CLIENT.lock().unwrap();
    assert!(client.worker.is_none() && client.retry.is_some());
    client.retry = Some(Instant::now());
    drop(client);
    assert_eq!(rank(), ["tea"]);
    let started = Instant::now();
    while status() == Status::Starting && started.elapsed() < Duration::from_secs(50) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(status(), Status::Ready);
    assert_eq!(rank().first(), Some(&options[0]));
    assert!(matches!(status(), Status::Answered(_)));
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
        assert_eq!(probabilities(&answers, 2), Some(vec![0.1, 0.23]));
        for invalid in [
            json!({"q0": {"noul": 0.99}}),
            json!({"q0": {"noul": 0.99, "type":"choice"}, "q1":{"noul":0.0}}),
            json!({"q0": {"noul": 0.9}, "invented": {"noul": 1.0}}),
            json!({"q0": {"noul": 0.9}, "q1": {"noul": -0.5}}),
            json!({"q0": {"noul": 0.9}, "q1": {"choice": "new tag"}}),
        ] {
            assert_eq!(probabilities(&json!({"answers": invalid}), 2), None);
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
        assert_eq!(probabilities(&result, 2), Some(vec![0.76, 0.91]));
    }
}
