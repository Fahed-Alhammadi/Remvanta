//! Which small windows should be open, worked out from the core's events: one question
//! window for each request that waits for an answer, and one banner while this computer
//! is shared. Also what a window that opens later must be told to catch up.

use std::collections::BTreeMap;

use serde_json::Value;

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    OpenQuestion(String),
    CloseQuestion(String),
    ShowBanner,
    HideBanner,
}

#[derive(Default)]
pub struct Track {
    state: Option<String>,
    /// What the core last said about direct connections.
    direct: Option<String>,
    /// The last error that belongs to no session, until the main page has taken it.
    error: Option<String>,
    /// The main page listens. It is hidden when it is closed, and hears everything from then on.
    listens: bool,
    /// Requests nobody has answered, by session id, as the core sent them.
    requests: BTreeMap<String, String>,
    /// Sessions that have not ended, by session id, as the core last described them.
    sessions: BTreeMap<String, String>,
    /// Sessions in which this computer is the one being seen.
    hosting: Vec<String>,
    /// Requests the person here said yes to, until the core says how their session goes.
    answered: Vec<String>,
}

impl Track {
    /// Takes one event (its JSON text) and says what to do with the windows.
    pub fn apply(&mut self, json: &str) -> Vec<Action> {
        let Ok(event) = serde_json::from_str::<Value>(json) else { return Vec::new() };
        let id = field(&event, "session_id").to_owned();
        let mut actions = Vec::new();
        match field(&event, "event") {
            "state" => {
                self.state = Some(json.to_owned());
                // A new request, or a server that takes this computer: what went wrong before is over.
                if event["online"] == true || event["asking"].is_object() {
                    self.error = None;
                }
            }
            "error" if id.is_empty() && !self.listens => self.error = Some(json.to_owned()),
            "direct" => self.direct = Some(json.to_owned()),
            "session_requested" if !id.is_empty() => {
                if self.requests.insert(id.clone(), json.to_owned()).is_none() {
                    actions.push(Action::OpenQuestion(id));
                }
            }
            "session" if !id.is_empty() => {
                if self.requests.remove(&id).is_some() {
                    actions.push(Action::CloseQuestion(id.clone()));
                }
                self.answered.retain(|held| held != &id);
                let state = field(&event, "state");
                if state == "ended" {
                    self.sessions.remove(&id);
                } else {
                    self.sessions.insert(id.clone(), json.to_owned());
                }
                let was = !self.hosting.is_empty();
                let shared = field(&event, "role") == "host" && matches!(state, "connecting" | "connected" | "reconnecting");
                self.hosting.retain(|held| held != &id);
                if shared {
                    self.hosting.push(id);
                }
                match (was, !self.hosting.is_empty()) {
                    (false, true) => actions.push(Action::ShowBanner),
                    (true, false) => actions.push(Action::HideBanner),
                    _ => {}
                }
            }
            _ => {}
        }
        actions
    }

    /// Whether anyone is asking for this computer or connected, either way round. The app
    /// does not restart itself for an update while this is so.
    pub fn busy(&self) -> bool {
        !self.requests.is_empty() || !self.sessions.is_empty() || !self.answered.is_empty()
    }

    /// The banner's window is gone. While someone is connected it is owed, so it comes back.
    pub fn banner_gone(&self) -> Vec<Action> {
        if self.hosting.is_empty() { Vec::new() } else { vec![Action::ShowBanner] }
    }

    /// The names of the computers that see this one right now.
    pub fn guests(&self) -> Vec<String> {
        let name = |id: &String| {
            let session: Value = serde_json::from_str(self.sessions.get(id)?).ok()?;
            Some(field(&session, "peer_name").to_owned())
        };
        self.hosting.iter().filter_map(name).map(|name| if name.trim().is_empty() { "Someone".into() } else { name }).collect()
    }

    /// The person answered a request here. Its question window goes at once.
    /// After a yes the computer stays busy: the session is on its way.
    pub fn decided(&mut self, session_id: &str, approve: bool) -> Vec<Action> {
        match self.requests.remove(session_id) {
            Some(_) => {
                if approve {
                    self.answered.push(session_id.to_owned());
                }
                vec![Action::CloseQuestion(session_id.to_owned())]
            }
            None => Vec::new(),
        }
    }

    /// The same for a page that has just begun to listen. `main`: the one that shows errors.
    pub fn ready(&mut self, main: bool) -> Vec<String> {
        let mut events = self.replay();
        if main {
            self.listens = true;
            events.extend(self.error.take());
        }
        events
    }

    /// The events that bring a newly opened window up to date, oldest kind first.
    pub fn replay(&self) -> Vec<String> {
        self.state.iter().chain(&self.direct).chain(self.requests.values()).chain(self.sessions.values()).cloned().collect()
    }
}

fn field<'a>(event: &'a Value, name: &str) -> &'a str {
    event.get(name).and_then(Value::as_str).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asked(id: &str) -> String {
        json!({"event": "session_requested", "session_id": id, "user_name": "Owner", "controller_name": "Chrome", "controller_platform": "browser",
            "capabilities": ["view"], "expires_at": ""})
        .to_string()
    }
    fn session(id: &str, role: &str, state: &str) -> String {
        json!({"event": "session", "session_id": id, "role": role, "state": state}).to_string()
    }

    #[test]
    fn a_request_opens_one_question_and_the_answer_closes_it() {
        let mut track = Track::default();
        assert_eq!(track.apply(&asked("s1")), [Action::OpenQuestion("s1".into())]);
        assert_eq!(track.apply(&asked("s1")), [], "the core repeated the request");
        assert_eq!(track.decided("s1", false), [Action::CloseQuestion("s1".into())]);
        assert_eq!(track.decided("s1", false), []);
    }

    #[test]
    fn a_request_that_moves_on_by_itself_closes_its_question() {
        let mut track = Track::default();
        track.apply(&asked("s1"));
        assert_eq!(track.apply(&session("s1", "host", "ended")), [Action::CloseQuestion("s1".into())]);
    }

    #[test]
    fn the_banner_shows_while_this_computer_is_shared_and_only_then() {
        let mut track = Track::default();
        assert_eq!(track.apply(&session("s1", "host", "requested")), []);
        assert_eq!(track.apply(&session("s1", "host", "connecting")), [Action::ShowBanner]);
        assert_eq!(track.apply(&session("s1", "host", "connected")), []);
        assert_eq!(track.apply(&session("s2", "host", "connected")), []);
        assert_eq!(track.apply(&session("s1", "host", "ended")), []);
        assert_eq!(track.apply(&session("s2", "host", "ended")), [Action::HideBanner]);
    }

    #[test]
    fn controlling_another_computer_shows_no_banner() {
        let mut track = Track::default();
        assert_eq!(track.apply(&session("s1", "controller", "connected")), []);
        assert!(track.guests().is_empty() && track.busy());
    }

    #[test]
    fn the_guests_are_the_ones_who_see_this_computer_now() {
        let mut track = Track::default();
        let guest = |id: &str, name: &str, state: &str| {
            json!({"event": "session", "session_id": id, "role": "host", "state": state, "peer_name": name}).to_string()
        };
        track.apply(&guest("s1", "Chrome", "requested"));
        assert!(track.guests().is_empty());
        track.apply(&guest("s1", "Chrome", "connected"));
        track.apply(&guest("s2", " ", "connecting"));
        assert_eq!(track.guests(), ["Chrome", "Someone"]);
        track.apply(&guest("s1", "Chrome", "ended"));
        assert_eq!(track.guests(), ["Someone"]);
    }

    #[test]
    fn an_unattended_session_shows_the_banner_with_no_question() {
        let mut track = Track::default();
        assert_eq!(track.apply(&session("s1", "host", "connected")), [Action::ShowBanner]);
    }

    #[test]
    fn a_new_window_is_told_the_state_the_open_requests_and_the_live_sessions() {
        let mut track = Track::default();
        let state = json!({"event": "state", "server": "x"}).to_string();
        track.apply(&state);
        track.apply(&asked("s1"));
        track.apply(&session("s2", "host", "connected"));
        track.apply(&session("s3", "host", "connected"));
        track.apply(&session("s3", "host", "ended"));
        assert_eq!(track.replay(), [state, asked("s1"), session("s2", "host", "connected")]);
    }

    #[test]
    fn the_main_page_learns_what_went_wrong_before_it_listened() {
        let state = |online: bool, asking: Value| json!({"event": "state", "online": online, "asking": asking}).to_string();
        let error =
            |code: &str, session: Value| json!({"event": "error", "code": code, "message": "No.", "session_id": session}).to_string();
        let (idle, rejected) = (state(false, Value::Null), error("JOIN_REJECTED", Value::Null));
        let mut track = Track::default();
        track.apply(&state(false, json!({"code": "123 456"})));
        track.apply(&error("STORE", Value::Null));
        track.apply(&rejected);
        track.apply(&error("CONNECTION_LOST", json!("s1")));
        track.apply(&idle);
        assert_eq!(track.ready(false), std::slice::from_ref(&idle), "a question's window does not show it");
        assert_eq!(track.ready(true), [idle.clone(), rejected.clone()], "after the state");
        assert_eq!(track.ready(true), std::slice::from_ref(&idle), "said once");
        track.apply(&rejected);
        assert_eq!(track.ready(true), [idle], "the page heard that one itself");
    }

    #[test]
    fn an_error_from_before_is_forgotten_once_it_is_over() {
        for over in [json!({"event": "state", "online": true}), json!({"event": "state", "online": false, "asking": {"code": "1"}})] {
            let mut track = Track::default();
            track.apply(&json!({"event": "error", "code": "JOIN_REJECTED", "message": "No.", "session_id": null}).to_string());
            track.apply(&over.to_string());
            assert_eq!(track.ready(true), [over.to_string()]);
        }
    }

    #[test]
    fn text_that_is_not_an_event_changes_nothing() {
        let mut track = Track::default();
        assert_eq!(track.apply("not json"), []);
        assert_eq!(track.replay(), Vec::<String>::new());
    }

    #[test]
    fn a_request_answered_with_yes_keeps_the_computer_busy_until_its_session_shows() {
        let mut track = Track::default();
        track.apply(&asked("s1"));
        assert_eq!(track.decided("s1", true), [Action::CloseQuestion("s1".into())]);
        assert!(track.busy(), "someone is about to connect: no restart for an update now");
        track.apply(&session("s1", "host", "connecting"));
        track.apply(&session("s1", "host", "ended"));
        assert!(!track.busy());
        track.apply(&asked("s2"));
        track.decided("s2", false);
        assert!(!track.busy(), "a refused request holds nothing");
    }

    #[test]
    fn a_banner_that_went_away_while_someone_is_connected_comes_back() {
        let mut track = Track::default();
        assert_eq!(track.banner_gone(), [], "nobody is connected: no banner is owed");
        track.apply(&session("s1", "host", "connected"));
        assert_eq!(track.banner_gone(), [Action::ShowBanner]);
        track.apply(&session("s1", "host", "ended"));
        assert_eq!(track.banner_gone(), []);
    }

    #[test]
    fn a_window_that_opens_late_learns_of_direct_connections() {
        let mut track = Track::default();
        track.apply(&json!({"event": "direct", "enabled": false}).to_string());
        let last = json!({"event": "direct", "enabled": true}).to_string();
        assert!(track.apply(&last).is_empty());
        assert_eq!(track.replay(), [last]);
    }

    #[test]
    fn the_computer_is_busy_from_a_request_until_the_last_session_has_ended() {
        let mut track = Track::default();
        assert!(!track.busy());
        track.apply(r#"{"event":"session_requested","session_id":"a","user_name":"Sam"}"#);
        assert!(track.busy(), "someone is asking");
        track.apply(r#"{"event":"session","session_id":"a","role":"host","state":"connected"}"#);
        track.apply(r#"{"event":"session","session_id":"b","role":"controller","state":"connecting","peer_name":"Den"}"#);
        track.apply(r#"{"event":"session","session_id":"a","role":"host","state":"ended"}"#);
        assert!(track.busy(), "this computer still controls another one");
        track.apply(r#"{"event":"session","session_id":"b","role":"controller","state":"ended"}"#);
        assert!(!track.busy());
    }
}
