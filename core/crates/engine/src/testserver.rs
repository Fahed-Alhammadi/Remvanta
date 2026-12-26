//! A server for tests that says what the test tells it to, over plain http on this computer.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use serde_json::{Value, json};

pub struct Answer {
    status: u16,
    headers: String,
    body: String,
}

impl Answer {
    /// `Value::Null` for no body.
    pub fn new(status: u16, body: Value) -> Answer {
        Answer { status, headers: String::new(), body: if body.is_null() { String::new() } else { body.to_string() } }
    }

    pub fn ok(body: Value) -> Answer {
        Answer::new(200, body)
    }

    /// A refusal in the form the Remvanta server gives it.
    pub fn error(status: u16, code: &str) -> Answer {
        Answer::new(status, json!({"error": {"code": code, "message": "No."}}))
    }

    pub fn with(mut self, name: &str, value: &str) -> Answer {
        self.headers += &format!("{name}: {value}\r\n");
        self
    }
}

pub struct TestServer {
    /// `http://127.0.0.1:<port>`
    pub address: String,
    asked: Arc<Mutex<Vec<String>>>,
    over: Arc<AtomicBool>,
}

impl TestServer {
    /// `answer` gets the path and the body of every request.
    pub fn start(answer: impl Fn(&str, &Value) -> Answer + Send + Sync + 'static) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (asked, over) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (paths, stop, answer) = (asked.clone(), over.clone(), Arc::new(answer));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let (paths, answer) = (paths.clone(), answer.clone());
                std::thread::spawn(move || serve(stream, &paths, &*answer));
            }
        });
        TestServer { address, asked, over }
    }

    /// The paths that were asked for, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        // Wakes the thread, so that it sees the word.
        let _ = TcpStream::connect(self.address.trim_start_matches("http://"));
    }
}

/// One request for each connection.
fn serve(stream: TcpStream, paths: &Mutex<Vec<String>>, answer: &dyn Fn(&str, &Value) -> Answer) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let path = line.split(' ').nth(1)?.to_owned();
    let mut length = 0;
    loop {
        line.clear();
        reader.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    paths.lock().unwrap().push(path.clone());
    let answer = answer(&path, &serde_json::from_slice(&body).unwrap_or_default());
    let mut stream = stream;
    write!(
        stream,
        "HTTP/1.1 {} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n{}",
        answer.status,
        answer.body.len(),
        answer.headers,
        answer.body
    )
    .ok()
}
