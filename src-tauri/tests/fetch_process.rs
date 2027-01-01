//! The real binary, run the way the app runs it for the network.

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn the_app_started_with_fetch_answers_and_exits() {
    let run = |request: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pet-agent")).arg("--fetch").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(request.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
    };
    let file = |ics| run(&format!(r#"{{"file":{{"source":"canvas","ics":"{ics}"}}}}"#));
    assert_eq!(file(r"BEGIN:VCALENDAR\nEND:VCALENDAR"), (Some(0), "{\"ok\":[]}\n".into(), String::new()));
    assert_eq!(file("no").1, "{\"error\":\"that is not a calendar this app can read\"}\n");
    // a request it can't read is not quoted back: it may hold a secret
    let (code, out, err) = run(r#"{"feed":{"url":"https://SECRET"}}"#);
    assert!(code == Some(2) && out.is_empty() && !err.contains("SECRET"));
}
