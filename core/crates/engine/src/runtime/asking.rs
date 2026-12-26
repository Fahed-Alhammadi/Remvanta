//! Asking a server to add this computer. The person types only the server's address; an owner
//! or admin accepts on the server's web page, where the same code is shown as here.
//!
//! Nothing of this computer changes before the yes: the server and the id are taken over when it
//! comes. A computer that is added already may ask again while its server refuses it or keeps it only
//! as an app, there or at another server, and it too stays what it is until the yes. The request itself is kept in the
//! state folder, so that a program that is started again in between (the service's helper is, when
//! someone signs in) goes on with the same code.
//!
//! The yes is written down there too before anything of an old enrollment is touched, and that file
//! goes last. So a computer that loses its power in between is the new one after its next start. The
//! server is told that a yes counts for nothing only when no file here speaks of it any more.
//!
//! The code protects both sides, but only if a person compares it. The server's side does before it
//! accepts. Over https the certificate says who the server is, and that is enough for this side.
//! Over plain http anybody on the network could play the server and say "accepted", so there the
//! person at this computer is asked too, before anything is believed.

use std::{sync::Arc, time::Duration};

use remvanta_protocol as protocol;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{sync::oneshot, time::Instant};
use uuid::Uuid;

use super::{Core, Internal, NotKept, now_unix};
use crate::api::{Api, ApiError, Auth, SERVER_TOO_OLD};
use crate::devkey::Key;
use crate::store::Identity;

/// How often the server is asked for the answer.
const EVERY: Duration = Duration::from_secs(2);
/// A little longer than a server keeps a request, for one that stopped answering.
const AT_MOST: u64 = 16 * 60;

/// What a person sees while this computer waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asking {
    pub server: String,
    /// Empty until the server took the request.
    pub code: String,
    /// The server says yes, but over plain http: this computer waits for `confirm_asking`, the
    /// word of the person here that its web page shows the same code.
    #[serde(default)]
    pub confirm: bool,
    /// What the one who asked gave with the command, to know its own request by.
    #[serde(default)]
    pub request: String,
}

/// A request the server has, as it is kept while the answer is out.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Kept {
    server: String,
    info: Value,
    id: Uuid,
    secret: String,
    proof: String,
    code: String,
    unattended: bool,
    since: u64,
    key: (String, String),
    request: String,
    /// Asked by a computer that was added already.
    #[serde(default)]
    again: bool,
    /// The yes, as soon as this computer believes it. From then on the server is not needed any more.
    #[serde(default)]
    accepted: Option<Accepted>,
}

/// A request that is out.
pub(super) struct Asked {
    number: u64,
    shown: Asking,
    unattended: bool,
    key: Option<Arc<Key>>,
    /// Sent to: the request is taken back. Dropped: this program ends, and the request stays.
    stop: Option<oneshot::Sender<()>>,
    /// The yes that waits for the person here.
    accepted: Option<Accepted>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Accepted {
    info: Value,
    device_id: Uuid,
    name: String,
}

pub(super) enum News {
    /// The key was made. The core holds it, so that it is removed however this ends.
    Key(Arc<Key>),
    Kept(Box<Kept>),
    Accepted(Accepted),
    /// The time is up for the person here to confirm a yes. The core ends the request, or has taken it
    /// over already: only it knows.
    Late,
    Failed(ApiError),
}

struct Request {
    server: String,
    about: Value,
    unattended: bool,
    request: String,
    again: bool,
    hardware: Option<crate::devkey::Hardware>,
}

fn too_late() -> ApiError {
    ApiError::new("JOIN_TIMEOUT", "There was no answer in time. Check your server and ask again.")
}

fn unreadable() -> ApiError {
    ApiError::new("BAD_RESPONSE", "The server sent an answer the app could not read.")
}

/// An answer that says nothing about the request: the network, the proxy, or a server that is starting.
fn passing(error: &ApiError) -> bool {
    error.status == 0 && error.code == "UNREACHABLE" || error.status >= 500 || error.status == 429
}

/// Whether the person here must say that the codes are the same. This computer itself is no network.
pub(crate) fn needs_confirming(server: &str) -> bool {
    let Ok(url) = url::Url::parse(server) else { return true };
    let here = match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    };
    url.scheme() != "https" && !here
}

/// The first steps: who the server is, a key, and the request.
async fn ask(request: Request, news: &impl Fn(News)) -> Result<Kept, ApiError> {
    let api = Api::strict(&request.server);
    let none = Auth::default();
    let info = api.get("/server/info", &none).await?;
    if info["name"] != "Remvanta" {
        return Err(ApiError::new("NOT_REMVANTA", "That address did not answer as a Remvanta server."));
    }
    let server_key =
        info["signing_key"].as_str().and_then(|key| protocol::decode(key).ok()).filter(|key| !key.is_empty()).ok_or_else(unreadable)?;
    let no_key = || ApiError::new("NO_KEY", "This computer could not make a device key.");
    let key = Arc::new(Key::generate(request.hardware.as_ref()).map_err(|_| no_key())?);
    news(News::Key(key.clone()));
    let public = key.public_key();
    let secret = protocol::random::<32>().map_err(|_| no_key())?;
    let mut body = request.about;
    body["public_key"] = protocol::encode(&public).into();
    body["key_protection"] = key.protection().into();
    body["commitment"] = protocol::encode(&protocol::join_commitment(&public, &secret)).into();
    let taken = api.post("/agent/join", body, &none).await.map_err(|error| match error.status {
        // A server from before this way of adding a computer.
        404 => ApiError::new(SERVER_TOO_OLD.0, SERVER_TOO_OLD.1),
        _ => error,
    })?;
    let id = taken["id"].as_str().and_then(|id| Uuid::parse_str(id).ok()).ok_or_else(unreadable)?;
    let nonce =
        taken["nonce"].as_str().and_then(|nonce| protocol::decode(nonce).ok()).filter(|nonce| nonce.len() == 32).ok_or_else(unreadable)?;
    let proof = key.sign(&protocol::join_message(id, &nonce, &secret, &public)).map_err(|_| no_key())?;
    Ok(Kept {
        server: request.server,
        info,
        id,
        secret: protocol::encode(&secret),
        proof,
        code: protocol::join_code(&server_key, &public, &secret, &nonce),
        unattended: request.unattended,
        since: now_unix(),
        key: key.kept(),
        request: request.request,
        again: request.again,
        accepted: None,
    })
}

/// Asks for the answer until there is one, or until the request is taken back. `shown`: the code was on
/// the screen before. However it ends, the server is told, unless it said the end itself: else a computer
/// that was accepted meanwhile would stay there as a dead entry.
async fn wait(kept: Kept, shown: bool, news: &impl Fn(News), stop: oneshot::Receiver<()>) -> Result<(), ApiError> {
    let ended = answer(&kept, shown, news, stop).await;
    let leave = match &ended {
        Ok(leave) => *leave,
        Err(error) => !matches!(error.code.as_str(), "JOIN_REJECTED" | "JOIN_GONE"),
    };
    if leave {
        let path = format!("/agent/join/{}/leave", kept.id);
        let _ = Api::strict(&kept.server).post(&path, json!({"secret": kept.secret}), &Auth::default()).await;
    }
    ended.map(drop)
}

/// True when the request is to be taken back. Once the core heard the yes this decides nothing any more:
/// the core may have taken it over, and a request that is taken back then would remove this computer.
async fn answer(kept: &Kept, mut shown: bool, news: &impl Fn(News), mut stop: oneshot::Receiver<()>) -> Result<bool, ApiError> {
    let api = Api::strict(&kept.server);
    let none = Auth::default();
    let path = format!("/agent/join/{}", kept.id);
    let question = json!({"secret": kept.secret, "proof": kept.proof});
    // By the clock of the computer for one that was kept, and never longer than that from now.
    let left = AT_MOST.saturating_sub(now_unix().saturating_sub(kept.since));
    let until = Instant::now() + Duration::from_secs(left);
    loop {
        let said = api.post(&path, question.clone(), &none).await;
        // The first time tells the server the secret, and nobody can have accepted before that.
        // From then on the code is on both screens, also when this answer was lost.
        let first = !std::mem::replace(&mut shown, true);
        match said {
            Ok(answer) => match answer["state"].as_str() {
                Some("waiting") => {}
                Some("accepted") if !first => {
                    let device = &answer["device"];
                    let device_id = device["id"].as_str().and_then(|id| Uuid::parse_str(id).ok()).ok_or_else(unreadable)?;
                    let name = device["name"].as_str().unwrap_or_default().to_owned();
                    news(News::Accepted(Accepted { info: kept.info.clone(), device_id, name }));
                    tokio::select! {
                        word = &mut stop => return Ok(word.is_ok()),
                        () = tokio::time::sleep_until(until) => news(News::Late),
                    }
                    return Ok(stop.await.is_ok());
                }
                Some("rejected") => {
                    return Err(ApiError::new("JOIN_REJECTED", "The request was rejected on the server's web page."));
                }
                _ => return Err(unreadable()),
            },
            Err(error) if passing(&error) => {}
            Err(error) if error.code == "JOIN_GONE" => {
                return Err(ApiError::new(
                    "JOIN_GONE",
                    "The request is no longer on the server. Ask again, and accept it on the server's web page within 15 minutes.",
                ));
            }
            Err(error) => return Err(error),
        }
        if Instant::now() > until {
            return Err(too_late());
        }
        tokio::select! {
            word = &mut stop => {
                return Ok(word.is_ok());
            }
            () = tokio::time::sleep(EVERY) => {}
        }
    }
}

impl Core {
    pub(super) fn asking(&self) -> Option<Asking> {
        self.asked.as_ref().map(|asked| asked.shown.clone())
    }

    /// Why this computer cannot be added now: it is added, and its server takes it as a computer.
    pub(super) fn already_added(&self) -> Option<(&'static str, &'static str)> {
        (self.enrolled() && self.refused.is_empty() && self.app_only != Some(true))
            .then_some(("ALREADY_ADDED", "This computer is already added to a server. Remove it there first."))
    }

    /// Asks a server to add this computer. Answered with `state` (its `asking` holds the code) and
    /// in the end with a `state` that says enrolled, or an `error` and a `state` without `asking`.
    pub(super) fn ask_to_join(&mut self, address: &str, name: &str, unattended: bool, mark: String) {
        // Whatever comes of this one, an earlier request is over.
        self.stop_asking();
        if self.config.can_host && !self.config.trial && self.finish_earlier() {
            return self.emit_state();
        }
        let refused = if !self.config.can_host || self.config.trial {
            Some(("CANNOT_HOST", "This computer is not shared by this app."))
        } else {
            self.already_added()
        };
        let server = match refused.map_or_else(|| crate::api::typed_address(address), Err) {
            Ok(server) => server,
            Err((code, message)) => {
                self.error(code, message, None);
                return self.emit_state();
            }
        };
        let name = if name.trim().is_empty() { self.config.computer_name.trim() } else { name.trim() };
        let about = json!({"name": name, "platform": self.config.platform, "os_version": self.config.os_version, "agent_version": self.config.app_version});
        let request = Request {
            server: server.clone(),
            about,
            unattended,
            request: mark.clone(),
            again: self.enrolled(),
            hardware: self.config.hardware.clone(),
        };
        let (number, stopped, tell) =
            self.start_asking(Asking { server, code: String::new(), confirm: false, request: mark }, unattended, None);
        log!("this computer asks to be added (request {number})");
        tokio::spawn(async move {
            let done = match ask(request, &tell).await {
                Ok(kept) => {
                    tell(News::Kept(Box::new(kept.clone())));
                    wait(kept, false, &tell, stopped).await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = done {
                tell(News::Failed(error));
            }
        });
        self.emit_state();
    }

    /// Goes on with a request that was out when this program ended.
    pub(super) fn go_on_asking(&mut self) {
        let Some(kept) = self.store.asking() else { return };
        // A trial has a copy of the folder. The request is the installed version's.
        if self.config.trial {
            return;
        }
        let age = now_unix().saturating_sub(kept.since);
        let key = Key::from_kept(&kept.key, self.config.hardware.as_ref()).map(Arc::new);
        if let Some(accepted) = &kept.accepted {
            // The secure hardware may answer at the next start.
            let Some(key) = key else { return log!("the key this computer was accepted with cannot be reached") };
            return self.finish_accepted(&kept, accepted, key);
        }
        let Some(key) = key else { return self.forget_asking() };
        if !self.config.can_host || (self.enrolled() && !kept.again) || age >= AT_MOST {
            key.destroy();
            return self.forget_asking();
        }
        let shown = Asking { server: kept.server.clone(), code: kept.code.clone(), confirm: false, request: kept.request.clone() };
        let (number, stopped, tell) = self.start_asking(shown, kept.unattended, Some(key));
        log!("this computer goes on asking to be added (request {number})");
        tokio::spawn(async move {
            if let Err(error) = wait(kept, true, &tell, stopped).await {
                tell(News::Failed(error));
            }
        });
    }

    fn start_asking(
        &mut self,
        shown: Asking,
        unattended: bool,
        key: Option<Arc<Key>>,
    ) -> (u64, oneshot::Receiver<()>, impl Fn(News) + Send + Sync + 'static) {
        self.asks += 1;
        let number = self.asks;
        let (stop, stopped) = oneshot::channel();
        self.asked = Some(Asked { number, shown, unattended, key, stop: Some(stop), accepted: None });
        let internal = self.internal.clone();
        (number, stopped, move |news| drop(internal.send(Internal::Asking(number, news))))
    }

    /// Takes a request back, if one is out. Its key goes with it.
    pub(super) fn stop_asking(&mut self) {
        if let Some(mut asked) = self.asked.take() {
            if let Some(stop) = asked.stop.take() {
                let _ = stop.send(());
            }
            if let Some(key) = asked.key.take() {
                key.destroy();
            }
        }
        // Also one that could not be removed earlier: it must not add this computer again. But a yes that
        // is only half taken over stays, for the files need it.
        if self.unfinished().is_none() {
            self.forget_asking();
        }
    }

    pub(super) fn forget_asking(&self) {
        if let Err(error) = self.store.forget_asking() {
            log!("the request to be added could not be removed: {error:#}");
        }
    }

    /// A yes that is written down and not taken over: something could not be saved.
    fn unfinished(&self) -> Option<(Kept, Accepted)> {
        let kept = self.store.asking()?;
        let accepted = kept.accepted.clone().filter(|accepted| self.identity.device_id != Some(accepted.device_id))?;
        Some((kept, accepted))
    }

    /// Takes such a yes over now. False when there is none, or no key for it.
    fn finish_earlier(&mut self) -> bool {
        let Some((kept, accepted)) = self.unfinished() else { return false };
        let Some(key) = Key::from_kept(&kept.key, self.config.hardware.as_ref()) else { return false };
        self.finish_accepted(&kept, &accepted, Arc::new(key));
        true
    }

    /// The person here says that the server's web page shows this code. A word about another
    /// request counts for nothing.
    pub(super) fn confirm_asking(&mut self, code: &str) {
        if let Some(accepted) = self.asked.as_mut().filter(|asked| asked.shown.code == code).and_then(|asked| asked.accepted.take()) {
            self.take_accepted(accepted);
        }
    }

    fn take_accepted(&mut self, accepted: Accepted) {
        let Some(Asked { shown, unattended, key: Some(key), stop, .. }) = self.asked.take() else { return };
        let noted = match self.store.asking() {
            Some(kept) => self.store.save_asking(&Kept { accepted: Some(accepted.clone()), ..kept }),
            // It could not be kept when it went out. This works without it.
            None => Ok(()),
        };
        let noted = noted.map_err(|error| NotKept { error, as_before: true });
        match noted.and_then(|()| self.replace_enrollment(&shown.server, &accepted, key.clone(), unattended)) {
            Ok(()) => log!("this computer was accepted on the server's web page"),
            Err(NotKept { error, as_before }) => {
                let gone = as_before.then(|| self.store.forget_asking());
                if let Some(Ok(())) = gone {
                    key.destroy();
                    // Accepted there and not kept here: the server is told, so that no dead entry stays.
                    if let Some(stop) = stop {
                        let _ = stop.send(());
                    }
                } else {
                    // The files or the note still speak of the yes. So it has to stay true.
                    log!("the next start, or the next request, takes the yes over");
                }
                self.error("STORE", &format!("This computer was accepted, but that could not be saved here: {error}"), None);
            }
        }
        self.emit_state();
    }

    /// This program ended in the middle of taking over a yes.
    fn finish_accepted(&mut self, kept: &Kept, accepted: &Accepted, key: Arc<Key>) {
        let taken = self.identity.device_id == Some(accepted.device_id)
            && self.key.as_ref().is_some_and(|own| own.public_key() == key.public_key());
        if taken {
            // Only the end was missing. The switches may have been changed since.
            self.forget_pins();
            return self.forget_asking();
        }
        match self.replace_enrollment(&kept.server, accepted, key, kept.unattended) {
            Ok(()) => log!("this computer was accepted before the last stop"),
            // The file stays for the next start.
            Err(NotKept { error, .. }) => {
                self.error("STORE", &format!("This computer was accepted, but that could not be saved here: {error}"), None)
            }
        }
    }

    /// Makes this computer the accepted one. The new enrollment is written first and the old one goes
    /// last. After an error the old one is as it was, if `as_before` says so.
    fn replace_enrollment(&mut self, server: &str, accepted: &Accepted, key: Arc<Key>, unattended: bool) -> Result<(), NotKept> {
        let word = |name: &str| accepted.info[name].as_str().unwrap_or_default().to_owned();
        let identity = Identity {
            server: server.to_owned(),
            organization: word("organization"),
            signing_key: word("signing_key"),
            device_id: Some(accepted.device_id),
            device_name: accepted.name.clone(),
            // Never what an earlier enrollment had, only what was asked for now.
            unattended: unattended && self.config.can_host,
            no_files: self.identity.no_files,
        };
        // A server that was set up anew has another signing key: it is a new server, whatever its address.
        let new_server = self.identity.server != identity.server || self.identity.signing_key != identity.signing_key;
        self.keep_device(&key, &identity, new_server)?;
        for id in self.server_sessions() {
            self.end(id, "unenrolled");
        }
        if new_server {
            self.tokens = None;
            self.user = Value::Null;
        }
        self.forget_pins();
        self.direct_listed(&[]);
        let old = self.key.take().filter(|old| old.public_key() != key.public_key());
        self.api = Some(Api::new(server));
        self.use_device(key, identity);
        if let Some(old) = old {
            old.destroy();
        }
        self.forget_asking();
        Ok(())
    }

    fn forget_pins(&mut self) {
        self.pins.clear();
        if let Err(error) = self.store.forget_pins() {
            log!("the keys of the old enrollment's computers could not be removed: {error:#}");
        }
    }

    pub(super) fn asking_news(&mut self, number: u64, news: News) {
        let Some(asked) = self.asked.as_mut().filter(|asked| asked.number == number) else {
            // Taken back meanwhile. A key that was made after that has no other owner.
            if let News::Key(key) = news {
                key.destroy();
            }
            return;
        };
        match news {
            News::Key(key) => asked.key = Some(key),
            News::Kept(kept) => {
                asked.shown.code = kept.code.clone();
                // Without this it still works, only not across a new start of the program.
                if let Err(error) = self.store.save_asking(&kept) {
                    log!("the request to be added could not be kept: {error:#}");
                }
                self.emit_state();
            }
            News::Failed(error) => {
                // The task that asked is over, and told the server itself.
                asked.stop = None;
                self.stop_asking();
                self.api_error(&error, None);
                self.emit_state();
            }
            News::Accepted(accepted) if needs_confirming(&asked.shown.server) => {
                asked.shown.confirm = true;
                asked.accepted = Some(accepted);
                self.emit_state();
            }
            News::Accepted(accepted) => self.take_accepted(accepted),
            News::Late => {
                self.stop_asking();
                self.api_error(&too_late(), None);
                self.emit_state();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_servers_own_answer_ends_a_request() {
        let error = |status, code: &str| ApiError { status, ..ApiError::new(code, "") };
        for wait in [error(0, "UNREACHABLE"), error(502, "ERROR"), error(503, "ERROR"), error(429, "RATE_LIMITED")] {
            assert!(passing(&wait), "{wait:?}");
        }
        for end in [error(404, "JOIN_GONE"), error(400, "INVALID"), error(0, "BAD_RESPONSE")] {
            assert!(!passing(&end), "{end:?}");
        }
    }

    #[test]
    fn over_plain_http_the_person_here_has_the_last_word() {
        for certain in
            ["https://remote.example.com", "HTTPS://192.168.1.20:8443", "http://localhost:8080", "http://127.0.0.1", "http://[::1]:8080"]
        {
            assert!(!needs_confirming(certain), "{certain}");
        }
        for open in ["http://192.168.1.20:8080", "http://nas", "http://localhost.lan", "nonsense"] {
            assert!(needs_confirming(open), "{open}");
        }
    }

    fn kept(server: &str, since: u64) -> Kept {
        Kept {
            server: server.into(),
            info: json!({}),
            id: Uuid::new_v4(),
            secret: String::new(),
            proof: String::new(),
            code: "123456".into(),
            unattended: true,
            since,
            key: Key::generate(None).unwrap().kept(),
            request: String::new(),
            again: false,
            accepted: None,
        }
    }

    #[tokio::test]
    async fn after_the_yes_only_the_core_ends_a_request() {
        use crate::testserver::{Answer, TestServer};
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        // The core takes the request back, or it has taken the yes over.
        for back in [true, false] {
            let server = TestServer::start(|_, _| Answer::ok(json!({"state": "accepted", "device": {"id": Uuid::new_v4()}})));
            let left = |server: &TestServer| server.asked().iter().any(|path| path.ends_with("/leave"));
            let (tell, mut heard) = tokio::sync::mpsc::unbounded_channel();
            let (stop, stopped) = oneshot::channel();
            // Its time is up already.
            let kept = kept(&server.address, 0);
            let task = tokio::spawn(async move { wait(kept, true, &|news| drop(tell.send(news)), stopped).await });
            assert!(matches!(heard.recv().await, Some(News::Accepted(_))));
            assert!(matches!(heard.recv().await, Some(News::Late)));
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(!task.is_finished() && !left(&server));
            if back {
                stop.send(()).unwrap();
            } else {
                drop(stop);
            }
            assert!(task.await.unwrap().is_ok());
            assert_eq!(left(&server), back);
        }
    }

    #[tokio::test]
    async fn a_yes_that_nobody_confirms_in_time_is_over_unless_it_was_taken() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        for confirmed in [false, true] {
            let dir = std::env::temp_dir().join(format!("remvanta-late-{}", Uuid::new_v4()));
            let config = crate::runtime::refused_tests::config(&dir, None);
            let store = crate::store::Store::open(&dir).unwrap();
            let mut core = Core::new(config, store, Arc::new(|_| {}), None);
            // An address nobody answers at: only what this computer does by itself matters.
            let shown = Asking { server: "http://nas.invalid".into(), code: "123456".into(), confirm: false, request: String::new() };
            let key = Arc::new(Key::generate(None).unwrap());
            let (number, mut stopped, _) = core.start_asking(shown, true, Some(key));
            let device_id = Uuid::new_v4();
            core.asking_news(number, News::Accepted(Accepted { info: json!({}), device_id, name: "Office PC".into() }));
            assert!(core.asking().unwrap().confirm);
            if confirmed {
                core.confirm_asking("123456");
            }
            core.asking_news(number, News::Late);
            assert_eq!(core.asking(), None);
            assert_eq!(core.identity.device_id, confirmed.then_some(device_id));
            // Told to take it back, or left alone.
            assert_eq!(stopped.try_recv().is_ok(), !confirmed);
            if let Some(connector) = core.connector.take() {
                connector.abort();
            }
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
