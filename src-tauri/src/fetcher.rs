//! The task fetcher: the only code allowed on the network (spec PR-6), and it only reads.
//!
//! It runs as a process of its own: the app starts itself again with `--fetch`, one process per source, so
//! a stuck or crashing download can't touch the app or the other source. One `Request` comes in as JSON on
//! stdin, and one JSON reply goes out on stdout: { "ok": items } or { "error": message }.
//!
//! A feed address, a token and a client secret are secrets: they never go in an argument, a log or an
//! error message.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::Url;

use crate::ics::{google_events, parse_feed};

/// The OAuth client of docs/google_calendar_oauth.md.
#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Client {
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
}

// no Debug: it would print the secrets
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Request {
    /// Download a feed.
    Feed { source: String, url: String },
    /// An .ics file the user uploaded, which only needs parsing.
    File { source: String, ics: String },
    /// Read the primary calendar of a signed-in Google account.
    Account { client: Client, refresh_token: String },
    /// Sign in to Google through the browser. The reply is { "ok": { "refresh_token" } }.
    Connect(Client),
}

pub(crate) const MAX_BYTES: usize = 5_000_000;
const SIGN_IN: Duration = Duration::from_secs(300);
const SYNC: Duration = Duration::from_secs(120); // a whole source; each request has its own minute
const TIMED_OUT: i32 = 124;

const AUTH_URI: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
const EVENTS_URI: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
const SCOPE: &str = "https://www.googleapis.com/auth/calendar.readonly";

// ---- The process ----

/// Runs the fetcher once and returns its reply. The request goes in on stdin, so no secret shows in `ps`.
pub(crate) fn run_fetcher(request: &Request) -> Result<Value, String> {
    let cant_start = |e: std::io::Error| format!("can't start the task fetcher: {e}");
    let mut child = Command::new(std::env::current_exe().map_err(cant_start)?)
        .arg("--fetch")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(cant_start)?;
    // dropping stdin closes it, which is how the fetcher knows the request is complete
    let sent = child.stdin.take().unwrap().write_all(json!(request).to_string().as_bytes());
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    match out.status.code() {
        Some(0) => sent.map_err(|e| e.to_string()).and_then(|_| serde_json::from_slice(&out.stdout).map_err(|e| format!("bad fetcher reply: {e}"))),
        Some(TIMED_OUT) => Err("the task fetcher took too long and was stopped".into()),
        _ => Err("the task fetcher failed".into()),
    }
}

/// A-11: runs it once more if the process failed: it could not start, crashed or hung. An answer that is an error,
/// such as a wrong address or a refused sign-in, comes from a process that worked, and is not asked for again.
pub(crate) fn twice<T>(mut run: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    run().or_else(|e| {
        eprintln!("{e}; trying once more");
        run()
    })
}

/// Whether the reply says that there was no network: the two "could not reach" errors below.
pub(crate) fn unreachable(reply: &Value) -> bool {
    reply["error"].as_str().is_some_and(|error| error.starts_with("could not reach"))
}

/// The app waits on this process while it holds its sync lock, so the process must end, even when it is
/// stuck on a server that sends a byte at a time.
fn end_after(limit: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        std::process::exit(TIMED_OUT);
    });
}

/// What `--fetch` runs, in place of the app.
pub(crate) fn main() {
    let mut text = String::new();
    let request = std::io::stdin().read_to_string(&mut text).ok().and_then(|_| serde_json::from_str(&text).ok());
    let Some(request) = request else {
        eprintln!("the task fetcher could not read its request"); // and not why: that could quote a secret
        std::process::exit(2);
    };
    end_after(if matches!(request, Request::Connect(_)) { SIGN_IN + Duration::from_secs(60) } else { SYNC });
    println!("{}", run(&request, Utc::now(), &web));
}

/// The reply to one request: { "ok": ... } or { "error": a message that is safe to show }.
pub(crate) fn run(request: &Request, now: DateTime<Utc>, http: Http) -> Value {
    let reply = match request {
        Request::Feed { source, url } => download(url, http).and_then(|ics| read(source, &ics, now)),
        Request::File { source, ics } => read(source, ics, now),
        Request::Account { client, refresh_token } => account_events(client, refresh_token, now, http),
        Request::Connect(client) => connect(client, http, |url| drop(tauri_plugin_opener::open_url(url, None::<&str>))),
    };
    match reply {
        Ok(ok) => json!({ "ok": ok }),
        Err(error) => json!({ "error": error }),
    }
}

// ---- The network ----

pub(crate) enum HttpError {
    Status(u16),
    TooLarge,
    Unreachable, // and nothing more: the library's own message can hold the address
}

/// One request: the address, a form to POST (else it is a GET), and an access token. Tests pass a fake.
pub(crate) type Http<'a> = &'a dyn Fn(&str, Option<&[(&str, &str)]>, Option<&str>) -> Result<Vec<u8>, HttpError>;

pub(crate) fn web(url: &str, form: Option<&[(&str, &str)]>, token: Option<&str>) -> Result<Vec<u8>, HttpError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true) // redirects too
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let sent = match form {
        Some(form) => agent.post(url).send_form(form.iter().copied()),
        None => {
            let get = agent.get(url);
            match token {
                Some(token) => get.header("Authorization", format!("Bearer {token}")).call(),
                None => get.call(),
            }
        }
    };
    sent.and_then(|mut res| res.body_mut().with_config().limit(MAX_BYTES as u64).read_to_vec()).map_err(|e| match e {
        ureq::Error::StatusCode(code) => HttpError::Status(code),
        ureq::Error::BodyExceedsLimit(_) => HttpError::TooLarge,
        _ => HttpError::Unreachable,
    })
}

// ---- Feeds ----

fn download(url: &str, http: Http) -> Result<String, String> {
    let url = url.trim();
    let url = match url.get(..9) {
        Some(start) if start.eq_ignore_ascii_case("webcal://") => format!("https://{}", &url[9..]),
        _ => url.to_string(),
    };
    if !url.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("https://")) {
        return Err("a feed address must start with https://".into());
    }
    let body = http(&url, None, None).map_err(|e| match e {
        HttpError::Status(code) => format!("the server answered {code}"),
        HttpError::TooLarge => "the feed is larger than 5 MB".into(),
        HttpError::Unreachable => "could not reach that address".into(),
    })?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Calendar events are kept from yesterday to a month ahead; assignments are kept whatever their date.
fn window(now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    (now - TimeDelta::days(1), now + TimeDelta::days(30))
}

fn read(source: &str, ics: &str, now: DateTime<Utc>) -> Result<Value, String> {
    let (from, to) = window(now);
    // None: a login page, say
    parse_feed(ics, source, from, to).map(|items| json!(items)).ok_or("that is not a calendar this app can read".into())
}

// ---- Google by sign-in ----

/// One request to Google, answered in JSON. `refused` is the message for a 400 or 401.
fn ask(http: Http, url: &str, form: Option<&[(&str, &str)]>, token: Option<&str>, refused: Option<&str>) -> Result<Value, String> {
    let body = http(url, form, token).map_err(|e| match (e, refused) {
        (HttpError::Status(400 | 401), Some(refused)) => refused.to_string(),
        (HttpError::Status(code), _) => format!("the server answered {code}"),
        _ => "could not reach Google".into(),
    })?;
    serde_json::from_slice(&body).map_err(|_| "could not reach Google".into())
}

/// The primary calendar's events, in the window an .ics feed is read in.
fn account_events(client: &Client, refresh_token: &str, now: DateTime<Utc>, http: Http) -> Result<Value, String> {
    // the refresh token is traded for an access token that lives an hour and is never stored
    let grant = [("client_id", client.client_id.as_str()), ("client_secret", &client.client_secret), ("refresh_token", refresh_token), ("grant_type", "refresh_token")];
    let reply = ask(http, TOKEN_URI, Some(&grant), None, Some("Google sign-in has expired; sign in again"))?;
    let strange = "Google sent a reply this app can't read";
    let token = reply["access_token"].as_str().ok_or(strange)?;
    let (from, to) = window(now);
    let time = |t: DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    // singleEvents: Google expands repeating events
    let query = [("timeMin", time(from)), ("timeMax", time(to)), ("singleEvents", "true".into()), ("maxResults", "2500".into())];
    let first = Url::parse_with_params(EVENTS_URI, &query).map_err(|_| strange)?;
    let mut url = first.clone();
    let mut items = Vec::new();
    loop {
        let mut page = ask(http, url.as_str(), None, Some(token), None)?;
        if let Value::Array(found) = page["items"].take() {
            items.extend(found);
        }
        let Some(next) = page["nextPageToken"].as_str() else { return Ok(json!(google_events(&items))) };
        url = first.clone();
        url.query_pairs_mut().append_pair("pageToken", next);
    }
}

/// The page the browser opens: read-only calendar access, with PKCE, asking for a refresh token.
fn sign_in_url(client_id: &str, redirect: &str, state: &str, challenge: &str) -> Url {
    let query = [
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent"), // without it Google gives no refresh token on a second sign-in
    ];
    Url::parse_with_params(AUTH_URI, query).expect("a fixed address")
}

/// Reads one request the browser makes of us. Some(code) when it is Google's answer to this sign-in, where
/// the code is None if the user said no. Anything else (a favicon, a port scan) lacks our `state`.
fn sign_in_answer(mut stream: TcpStream, state: &str) -> Option<Option<String>> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let mut line = String::new();
    BufReader::new((&stream).take(8192)).read_line(&mut line).ok()?;
    let url = Url::parse("http://127.0.0.1").ok()?.join(line.split(' ').nth(1)?).ok()?;
    let get = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    let ours = get("state").as_deref() == Some(state);
    let text = if ours { "Done. You can close this tab and go back to Pet Agent." } else { "Nothing here." };
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    ours.then(|| get("code"))
}

/// Signs in through the browser and returns { "refresh_token" }. Waits SIGN_IN at most.
fn connect(client: &Client, http: Http, open_browser: impl Fn(&str)) -> Result<Value, String> {
    let failed = || "Sign-in was not completed".to_string();
    let random = || {
        let mut bytes = [0u8; 48];
        getrandom::fill(&mut bytes).map(|_| URL_SAFE_NO_PAD.encode(bytes)).map_err(|_| failed())
    };
    let (verifier, state) = (random()?, random()?);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| failed())?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr().map_err(|_| failed())?.port());
    let (tell, answer) = mpsc::channel();
    let ours = state.clone();
    std::thread::spawn(move || {
        // a thread each: a browser may open a connection early and leave it silent
        for stream in listener.incoming().flatten() {
            let (tell, state) = (tell.clone(), ours.clone());
            std::thread::spawn(move || sign_in_answer(stream, &state).map(|code| tell.send(code)));
        }
    });
    open_browser(sign_in_url(&client.client_id, &redirect, &state, &URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier))).as_str());
    let code = answer.recv_timeout(SIGN_IN).ok().flatten().ok_or_else(failed)?;
    let grant = [
        ("client_id", client.client_id.as_str()),
        ("client_secret", &client.client_secret),
        ("code", &code),
        ("code_verifier", &verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", &redirect),
    ];
    let tokens = ask(http, TOKEN_URI, Some(&grant), None, Some("Sign-in was not completed"))?;
    let token = tokens["refresh_token"].as_str().filter(|t| !t.is_empty()).ok_or_else(failed)?;
    Ok(json!({ "refresh_token": token }))
}

/// Nothing here touches the network: the requests are faked.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ics::tests::{CANVAS, GOOGLE};
    use std::cell::RefCell;

    const SECRET: &str = "https://school.instructure.com/feeds/calendars/user_SECRET.ics";

    fn now() -> DateTime<Utc> {
        "2026-10-05T00:00:00Z".parse().unwrap()
    }
    fn client() -> Client {
        Client { client_id: "id".into(), client_secret: "CLIENTSECRET".into() }
    }
    fn feed(url: &str, http: Http) -> Value {
        run(&Request::Feed { source: "canvas".into(), url: url.into() }, now(), http)
    }
    fn account(http: Http) -> Value {
        run(&Request::Account { client: client(), refresh_token: "REFRESHTOKEN".into() }, now(), http)
    }

    #[test]
    fn a_good_feed_is_parsed_and_webcal_is_https() {
        for url in [SECRET, " WebCal://school.instructure.com/feeds/calendars/user_SECRET.ics"] {
            let reply = feed(url, &|url, _, _| if url == SECRET { Ok(CANVAS.into()) } else { Err(HttpError::Unreachable) });
            assert_eq!(reply["ok"].as_array().unwrap().len(), 3, "{url}");
        }
    }

    #[test]
    fn only_https_is_opened() {
        for url in ["file:///etc/passwd", "http://example.com/a.ics", "/etc/passwd", ""] {
            let reply = feed(url, &|_, _, _| panic!("must not be opened"));
            assert_eq!(reply["error"], "a feed address must start with https://", "{url}");
        }
        // and the real one refuses it as well, which covers a redirect
        assert!(matches!(web("http://127.0.0.1:1/", None, None), Err(HttpError::Unreachable)));
    }

    #[test]
    fn errors_say_what_happened_and_never_the_url() {
        for (error, message) in [(HttpError::Status(404), "the server answered 404"), (HttpError::Unreachable, "could not reach that address"), (HttpError::TooLarge, "the feed is larger than 5 MB")] {
            let error = RefCell::new(Some(error));
            assert_eq!(feed(SECRET, &|_, _, _| Err(error.take().unwrap())), json!({ "error": message }));
        }
        // an empty list here would flag every upcoming task as removed
        for body in [&b""[..], b"<html>Please log in</html>", b"\xff\xfe"] {
            assert_eq!(feed(SECRET, &|_, _, _| Ok(body.into())), json!({ "error": "that is not a calendar this app can read" }));
        }
    }

    #[test]
    fn an_uploaded_file_is_parsed_without_a_download() {
        let reply = run(&Request::File { source: "google".into(), ics: GOOGLE.into() }, now(), &|_, _, _| panic!("no network"));
        assert!(reply["ok"].as_array().unwrap().iter().any(|i| i["title"] == "Dentist"));
    }

    /// The events of google.ics as Google's API lists them, plus two it must skip.
    fn api_events() -> Vec<Value> {
        let item = |uid: &str, title: &str, start: Value, end: Value| json!({ "iCalUID": uid, "summary": title, "start": start, "end": end });
        let mut gone = item("gone@google.com", "Called off", json!({ "date": "2026-10-09" }), json!({ "date": "2026-10-10" }));
        gone["status"] = json!("cancelled");
        vec![
            item("lecture123@google.com", "MATH 101 lecture", json!({ "dateTime": "2026-10-06T10:00:00-04:00" }), json!({ "dateTime": "2026-10-06T11:15:00-04:00" })),
            item("dentist456@google.com", "Dentist", json!({ "dateTime": "2026-10-07T18:00:00Z" }), json!({ "dateTime": "2026-10-07T19:00:00Z" })),
            item("holiday789@google.com", "No classes", json!({ "date": "2026-10-09" }), json!({ "date": "2026-10-10" })),
            gone,
            json!({ "iCalUID": "lecture123@google.com", "status": "cancelled" }),
        ]
    }

    #[test]
    fn a_signed_in_calendar_gives_the_rows_its_ics_file_gives() {
        // three pages, each read with the access token
        let (seen, mut pages) = (RefCell::new(Vec::new()), api_events().into_iter().map(|e| vec![e]).collect::<Vec<_>>());
        let last = pages.split_off(2).concat();
        pages.push(last);
        let pages = RefCell::new(pages.into_iter());
        let google = |url: &str, form: Option<&[(&str, &str)]>, token: Option<&str>| {
            seen.borrow_mut().push((url.to_string(), token.map(str::to_string)));
            if url == TOKEN_URI {
                assert!(form.unwrap().contains(&("refresh_token", "REFRESHTOKEN")) && form.unwrap().contains(&("grant_type", "refresh_token")));
                return Ok(br#"{"access_token":"ACCESSTOKEN"}"#.to_vec());
            }
            let mut page = json!({ "items": pages.borrow_mut().next().unwrap() });
            if pages.borrow().len() > 0 {
                page["nextPageToken"] = json!("next");
            }
            Ok(page.to_string().into_bytes())
        };
        let sorted = |items: Value| {
            let mut items = items.as_array().unwrap().clone();
            items.sort_by_key(|i| i["start_at"].to_string());
            items
        };
        let from_file = parse_feed(GOOGLE, "google", now(), "2026-10-12T00:00:00Z".parse().unwrap()).unwrap();
        assert_eq!(sorted(account(&google)["ok"].take()), sorted(json!(from_file)));
        let seen = seen.into_inner();
        assert_eq!(seen.len(), 4);
        for (i, (url, token)) in seen[1..].iter().enumerate() {
            assert!(url.starts_with(EVENTS_URI) && url.contains("singleEvents=true") && token.as_deref() == Some("ACCESSTOKEN"));
            assert_eq!(url.matches("pageToken=next").count(), usize::from(i > 0));
        }
    }

    #[test]
    fn a_refused_token_asks_for_a_new_sign_in_and_shows_no_secret() {
        for (code, message) in [(400, "Google sign-in has expired; sign in again"), (401, "Google sign-in has expired; sign in again"), (500, "the server answered 500")] {
            assert_eq!(account(&|_, _, _| Err(HttpError::Status(code))), json!({ "error": message }));
        }
        assert_eq!(account(&|_, _, _| Err(HttpError::Unreachable)), json!({ "error": "could not reach Google" }));
        assert_eq!(account(&|_, _, _| Ok(br#"{"REFRESHTOKEN":1}"#.to_vec())), json!({ "error": "Google sent a reply this app can't read" }));
    }

    #[test]
    fn sign_in() {
        let get = |address: &str, path: &str| {
            let mut stream = TcpStream::connect(address.trim_start_matches("http://")).unwrap();
            write!(stream, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        // the browser: `answer` is what Google sends back with the state
        let sign_in = |answer: &str| {
            let challenge = RefCell::new(String::new());
            let google = |url: &str, form: Option<&[(&str, &str)]>, _: Option<&str>| {
                let form = form.unwrap();
                let value = |name| form.iter().find(|(k, _)| *k == name).unwrap().1;
                assert_eq!((url, value("code"), value("client_secret")), (TOKEN_URI, "CODE", "CLIENTSECRET"));
                assert_eq!(URL_SAFE_NO_PAD.encode(Sha256::digest(value("code_verifier"))), *challenge.borrow());
                Ok(br#"{"access_token":"a","refresh_token":"NEWTOKEN"}"#.to_vec())
            };
            connect(&client(), &google, |url| {
                let url = Url::parse(url).unwrap();
                let value = |name: &str| url.query_pairs().find(|(k, _)| k == name).unwrap().1.into_owned();
                assert_eq!((value("scope"), value("code_challenge_method"), value("access_type")), (SCOPE.into(), "S256".into(), "offline".into()));
                assert!(!url.as_str().contains("SECRET"));
                *challenge.borrow_mut() = value("code_challenge");
                let here = value("redirect_uri");
                let _silent = TcpStream::connect(here.trim_start_matches("http://")).unwrap();
                // neither of these is the answer, and neither ends the wait
                assert!(get(&here, "/favicon.ico").contains("Nothing here"));
                assert!(get(&here, "/?code=EVIL&state=guess").contains("Nothing here"));
                assert!(get(&here, &format!("/?{answer}&state={}", value("state"))).contains("You can close this tab"));
            })
        };
        assert_eq!(sign_in("code=CODE"), Ok(json!({ "refresh_token": "NEWTOKEN" })));
        assert_eq!(sign_in("error=access_denied"), Err("Sign-in was not completed".into()));
    }

    #[test]
    fn a_failed_process_is_tried_once_more_and_an_error_reply_is_not() {
        let run = |replies: &[Result<Value, String>]| {
            let mut calls = 0;
            let last = twice(|| {
                calls += 1;
                replies[calls - 1].clone()
            });
            (calls, last)
        };
        let (good, refused, crash) = (Ok(json!({ "ok": [] })), Ok(json!({ "error": "the server answered 404" })), Err("the task fetcher failed".to_string()));
        assert_eq!(run(&[good.clone()]), (1, good.clone()));
        assert_eq!(run(&[refused.clone()]), (1, refused));
        assert_eq!(run(&[crash.clone(), good.clone()]), (2, good));
        assert_eq!(run(&[crash.clone(), crash.clone()]), (2, crash));
    }

    #[test]
    fn only_a_missing_network_is_unreachable() {
        assert!(unreachable(&feed(SECRET, &|_, _, _| Err(HttpError::Unreachable))));
        assert!(unreachable(&account(&|_, _, _| Err(HttpError::Unreachable))));
        assert!(!unreachable(&feed(SECRET, &|_, _, _| Err(HttpError::Status(404)))));
        assert!(!unreachable(&account(&|_, _, _| Err(HttpError::Status(400)))));
        assert!(!unreachable(&feed(SECRET, &|_, _, _| Ok(CANVAS.into()))));
    }

    #[test]
    fn a_stuck_fetch_is_ended() {
        // this test runs itself again as the process that gets stuck
        if std::env::var_os("STUCK_FETCH").is_some() {
            end_after(Duration::from_millis(200));
            std::thread::sleep(Duration::from_secs(20));
        }
        let mut stuck = Command::new(std::env::current_exe().unwrap());
        let status = stuck.args(["--exact", "fetcher::tests::a_stuck_fetch_is_ended"]).env("STUCK_FETCH", "1").stdout(Stdio::null()).status().unwrap();
        assert_eq!(status.code(), Some(TIMED_OUT));
    }
}
