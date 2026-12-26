//! A look at a server before anything is asked of it: whether the address a person typed is a
//! Remvanta server that this program can work with. Nothing is kept and nothing is changed.

use cargo_packager_updater::semver::Version;
use serde_json::Value;

use crate::api::{Api, ApiError, Auth, SERVER_TOO_OLD, typed_address};
use crate::runtime::needs_confirming;

/// The first server that takes a computer that asks to be added.
const OLDEST: (u64, u64) = (0, 11);

/// A server that can be asked to add this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFound {
    /// The address as it is used from here on: cleaned, and with `https://`.
    pub address: String,
    pub https: bool,
    /// The person at this computer has to compare the codes too (`Asking.confirm`).
    pub needs_confirming: bool,
}

/// Why not: a code for the app and a sentence for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookFailed {
    pub code: String,
    pub message: String,
}

impl From<ApiError> for LookFailed {
    fn from(error: ApiError) -> Self {
        LookFailed { code: error.code, message: error.message }
    }
}

/// Does this work and gives its result at once. A name lookup that is still out by then is left
/// behind: it cannot be stopped, and dropping the runtime would wait for it.
fn run<T>(work: impl Future<Output = T>) -> std::io::Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let done = runtime.block_on(work);
    runtime.shutdown_background();
    Ok(done)
}

/// Looks at the server at this address. Waits for the answer, 20 seconds at most.
pub fn look_at_server(address: &str) -> Result<ServerFound, LookFailed> {
    let server = typed_address(address).map_err(|(code, message)| ApiError::new(code, message))?;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    // On a thread of its own: the caller may be one that must not wait inside its own runtime.
    let asked = server.clone();
    let info = std::thread::spawn(move || {
        let failed = |_| ApiError::new("FAILED", "This computer could not start the connection.");
        run(async { Api::strict(&asked).get("/server/info", &Auth::default()).await }).map_err(failed)?
    })
    .join()
    .unwrap_or_else(|_| Err(ApiError::new("FAILED", "This computer could not start the connection.")));
    judge(server, info)
}

fn judge(server: String, info: Result<Value, ApiError>) -> Result<ServerFound, LookFailed> {
    let info = match info {
        Ok(info) if info["name"] == "Remvanta" => info,
        // Another web server says that it has no such page. A Remvanta server has its own codes.
        Err(error) if !(error.code == "ERROR" && (400..500).contains(&error.status)) => return Err(error.into()),
        _ => return Err(ApiError::new("NOT_REMVANTA", "That address did not answer as a Remvanta server.").into()),
    };
    if !new_enough(info["version"].as_str().unwrap_or_default(), env!("CARGO_PKG_VERSION")) {
        return Err(ApiError::new(SERVER_TOO_OLD.0, SERVER_TOO_OLD.1).into());
    }
    let https = server.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("https://"));
    Ok(ServerFound { needs_confirming: needs_confirming(&server), https, address: server })
}

/// Whether a server with this version can be asked. One that is no number (`dev`) was built by
/// somebody who knows what it can do. One with this program's own version belongs to it, also while
/// both still carry the number of the last release.
fn new_enough(version: &str, own: &str) -> bool {
    version == own || Version::parse(version).map_or(true, |version| (version.major, version.minor) >= OLDEST)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testserver::{Answer, TestServer};

    fn info(version: &str) -> Value {
        json!({"name": "Remvanta", "version": version, "organization": "Home", "signing_key": "AAAA"})
    }

    /// What a look says about a server that answers so.
    fn look(answer: impl Fn() -> Answer + Send + Sync + 'static) -> Result<ServerFound, String> {
        let server =
            TestServer::start(move |path, _| if path == "/api/v1/server/info" { answer() } else { Answer::error(404, "NOT_FOUND") });
        let found = look_at_server(&format!(" {}/ ", server.address));
        if let Ok(found) = &found {
            assert_eq!(found.address, server.address);
        }
        found.map_err(|failed| failed.code)
    }

    #[test]
    fn a_server_that_can_add_this_computer_is_found() {
        let found = look(|| Answer::ok(info("0.11.0"))).unwrap();
        assert!(!found.https);
        assert!(!found.needs_confirming, "nobody can stand between this computer and itself");
        assert!(look(|| Answer::ok(info("dev"))).is_ok());
    }

    #[test]
    fn a_server_that_cannot_is_told_apart() {
        assert_eq!(look(|| Answer::ok(info("0.9.0"))).unwrap_err(), "SERVER_TOO_OLD");
        assert_eq!(look(|| Answer::ok(json!({"name": "Other"}))).unwrap_err(), "NOT_REMVANTA");
        assert_eq!(look(|| Answer::ok(Value::Null)).unwrap_err(), "NOT_REMVANTA");
        assert_eq!(look(|| Answer::new(404, Value::Null)).unwrap_err(), "NOT_REMVANTA");
        assert_eq!(look(|| Answer::error(429, "RATE_LIMITED")).unwrap_err(), "RATE_LIMITED");
        assert_eq!(look(|| Answer::new(502, Value::Null)).unwrap_err(), "ERROR");
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let other = TestServer::start(|_, _| Answer::ok(info("dev")));
        let to = format!("{}/api/v1/server/info", other.address);
        assert_eq!(look(move || Answer::new(302, Value::Null).with("Location", &to)).unwrap_err(), "REDIRECTED");
        assert!(other.asked().is_empty());
    }

    #[test]
    fn a_look_works_from_inside_a_runtime() {
        let server = TestServer::start(|_, _| Answer::ok(info("dev")));
        let address = server.address.clone();
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        assert!(runtime.block_on(async move { look_at_server(&address) }).is_ok());
    }

    #[test]
    fn a_name_lookup_that_hangs_is_left_behind() {
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let begun = std::time::Instant::now();
        // As a lookup does it: a blocking call that goes on after nobody wants its answer.
        let (started, running) = tokio::sync::oneshot::channel();
        run(async move {
            tokio::task::spawn_blocking(move || {
                let _ = started.send(());
                ended.recv_timeout(std::time::Duration::from_secs(20))
            });
            running.await
        })
        .unwrap()
        .unwrap();
        assert!(begun.elapsed() < std::time::Duration::from_secs(10));
        drop(end);
    }

    #[test]
    fn nobody_there_and_a_bad_address_say_so() {
        let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(look_at_server(&format!("http://{nobody}")).unwrap_err().code, "UNREACHABLE");
        // Never asked: plain http is not for the internet.
        assert_eq!(look_at_server("http://remvanta.example.com").unwrap_err().code, "INSECURE_ADDRESS");
        assert_eq!(look_at_server("").unwrap_err().code, "BAD_ADDRESS");
    }

    #[test]
    fn plain_http_on_the_own_network_wants_the_codes_compared() {
        let judged = |address: &str| judge(address.to_owned(), Ok(info("0.11.0"))).unwrap();
        let found = judged("http://192.168.1.20:8080");
        assert!(!found.https && found.needs_confirming);
        let found = judged("HTTPS://remvanta.example.com");
        assert!(found.https && !found.needs_confirming);
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        for good in ["0.11.0", "0.11.0-rc.1", "0.12.3", "1.0.0", "dev", "", "main-3f2a", "0.10.0"] {
            assert!(new_enough(good, "0.10.0"), "{good}");
        }
        for old in ["0.10.0", "0.10.9", "0.9.0", "0.2.0"] {
            assert!(!new_enough(old, "0.11.0"), "{old}");
        }
        assert!(!new_enough("0.9.0", "0.10.0"));
    }
}
