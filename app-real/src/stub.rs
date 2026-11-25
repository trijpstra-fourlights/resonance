//! Stand-ins for the services this app may not reach in a test.
//!
//! agents.md keeps the rule: "stub freely for upstream services". Every test
//! that would otherwise need Qobuz to be running, signed in and reachable uses
//! `StubUpstream` below, so the suite runs with no network, no account and no
//! sound card — and a test never depends on what Qobuz happens to answer today.
//!
//! Compiled only for `cargo test` (see `main.rs`), so the released program
//! carries none of it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::qobuz::{Api, Upstream};

/// One request the app made, kept so a test can assert on it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

impl Asked {
    /// The value of one request header, or `None` if it was not sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct StubInner {
    /// Replies matched by a piece of the URL, so a test can answer by endpoint
    /// without caring which order the calls arrive in — the library read makes
    /// four of them at once, and its order is whatever the threads decide.
    routes: Mutex<Vec<(String, Result<String, String>)>>,
    /// Replies with no route, handed out in the order they were scripted.
    replies: Mutex<VecDeque<Result<String, String>>>,
    /// Every request made, in the order it arrived.
    asked: Mutex<Vec<Asked>>,
}

/// A Qobuz that never opens a socket: it hands back the bodies it was scripted
/// with and remembers what it was asked for. A call with no script answers as
/// a failure, so a test that expects a reply cannot pass by accident.
///
/// Cloneable, and every clone shares the same script and log, so a test can
/// keep one handle while an `Api` holds another.
#[derive(Clone, Default)]
pub struct StubUpstream {
    inner: Arc<StubInner>,
}

impl StubUpstream {
    pub fn new() -> StubUpstream {
        StubUpstream::default()
    }

    /// Answer any call whose URL contains `contains` with `body` — for a test
    /// about one endpoint, or about calls that arrive in no fixed order.
    pub fn route(self, contains: impl Into<String>, body: impl Into<String>) -> StubUpstream {
        self.route_result(contains, Ok(body.into()))
    }

    /// The same, answering with Qobuz's own failure wording.
    pub fn route_fail(self, contains: impl Into<String>, error: impl Into<String>) -> StubUpstream {
        self.route_result(contains, Err(error.into()))
    }

    fn route_result(self, contains: impl Into<String>, result: Result<String, String>) -> StubUpstream {
        self.inner
            .routes
            .lock()
            .expect("stub routes")
            .push((contains.into(), result));
        self
    }

    /// Script one more reply for the next unrouted call. Chain them in call
    /// order: `StubUpstream::new().reply(a).reply(b)`.
    pub fn reply(self, body: impl Into<String>) -> StubUpstream {
        self.inner
            .replies
            .lock()
            .expect("stub reply queue")
            .push_back(Ok(body.into()));
        self
    }

    /// The same, answering with Qobuz's own failure wording.
    pub fn fail(self, error: impl Into<String>) -> StubUpstream {
        self.inner
            .replies
            .lock()
            .expect("stub reply queue")
            .push_back(Err(error.into()));
        self
    }

    /// Everything asked of this stub, oldest first.
    pub fn asked(&self) -> Vec<Asked> {
        self.inner.asked.lock().expect("stub request log").clone()
    }

    /// The most recent request, or a blank one if none was made.
    pub fn last(&self) -> Asked {
        self.inner
            .asked
            .lock()
            .expect("stub request log")
            .last()
            .cloned()
            .unwrap_or_default()
    }

    /// How many calls were made.
    pub fn times_asked(&self) -> usize {
        self.inner.asked.lock().expect("stub request log").len()
    }
}

impl Upstream for StubUpstream {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
        self.inner
            .asked
            .lock()
            .expect("stub request log")
            .push(Asked {
                url: url.to_string(),
                headers: headers
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                    .collect(),
            });
        let routed = self
            .inner
            .routes
            .lock()
            .expect("stub routes")
            .iter()
            .find(|(contains, _)| url.contains(contains.as_str()))
            .map(|(_, result)| result.clone());
        if let Some(result) = routed {
            return result;
        }
        self.inner
            .replies
            .lock()
            .expect("stub reply queue")
            .pop_front()
            .unwrap_or_else(|| Err("the stub upstream was not scripted for this call".to_string()))
    }
}

/// An `Api` whose upstream is `stub` — no socket, no account needed. The stub
/// is borrowed, so the caller keeps its own handle for reading the log.
pub fn api(app_id: &str, token: Option<&str>, stub: &StubUpstream) -> Api {
    Api::with_upstream(app_id, token, Box::new(stub.clone()))
}
