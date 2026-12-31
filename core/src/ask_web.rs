//! Requests of a core that runs as WebAssembly: the web engine around it makes them, and waits for the
//! whole answer. `ask.rs` does the same on the other systems.
use crate::aside;
use std::io::{Cursor, Read};
use std::time::Duration;

#[link(wasm_import_module = "ipanatv")]
unsafe extern "C" {
    /// Asks with `question`: how, the address, the seconds that it may take, and then the names and what
    /// is in the headers, each on a line. Returns the status, or below 0: -1 not reached, -2 too slow.
    fn ask(question: *const u8, length: usize, body: *const u8, body_length: usize) -> i32;
    /// The same without waiting: -3 as long as there is no answer to the question with this number. It is
    /// asked after so many milliseconds.
    fn ask_later(number: i32, pause: u32, question: *const u8, length: usize, body: *const u8, body_length: usize) -> i32;
    fn answer_is_there(number: i32) -> i32;
    /// How long a part of the answer is: 0 its body, 1 its headers, 2 the address that it came from.
    fn length(part: i32) -> usize;
    /// Copies that part, and lets go of it.
    fn take(part: i32, to: *mut u8);
}

/// So long any answer may take, if nothing else is said.
const PATIENCE: Duration = Duration::from_secs(120);

pub struct Request {
    question: String,
    headers: String,
    limit: Duration,
}

impl Request {
    pub fn new(method: &str, url: &str) -> Self {
        Self { question: format!("{method}\n{url}"), headers: String::new(), limit: PATIENCE }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push_str(&format!("\n{name}\n{}", value.replace(['\r', '\n'], " ")));
        self
    }

    /// So long everything may take.
    pub fn within(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    /// So long the server may be silent. The web engine gives only whole answers, so this can't be told.
    pub fn silence(self, _: Duration) -> Self {
        self
    }

    pub fn send(self, body: &[u8]) -> Result<Response, String> {
        let question = format!("{}\n{}{}", self.question, self.limit.as_secs().max(1), self.headers);
        let changes = !self.question.starts_with("GET\n");
        let later = aside::answered(&self.question, changes, |number, pause| match unsafe { ask_later(number, pause, question.as_ptr(), question.len(), body.as_ptr(), body.len()) } {
            -3 => None,
            status => Some(Self::read(status)),
        });
        later.unwrap_or_else(|| Self::read(unsafe { ask(question.as_ptr(), question.len(), body.as_ptr(), body.len()) }))
    }

    fn read(status: i32) -> Result<Response, String> {
        let part = |n| {
            let mut bytes = vec![0u8; unsafe { length(n) }];
            unsafe { take(n, bytes.as_mut_ptr()) };
            bytes
        };
        match status {
            -2 => Err("the server didn't answer in time".into()),
            s if s <= 0 => Err("couldn't connect to the server".into()),
            s => Ok(Response { status: s as u16, body: part(0), headers: String::from_utf8_lossy(&part(1)).into_owned(), url: String::from_utf8_lossy(&part(2)).into_owned() }),
        }
    }
}

pub fn is_there(number: i32) -> bool {
    unsafe { answer_is_there(number) != 0 }
}

#[derive(Clone)]
pub struct Response {
    pub status: u16,
    body: Vec<u8>,
    headers: String,
    pub url: String,
}

impl Response {
    pub fn header(&self, name: &str) -> &str {
        self.headers.lines().filter_map(|l| l.split_once(':')).find(|(n, _)| n.trim().eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.trim())
    }
    pub fn is_good(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn into_reader(self) -> impl Read + Send + 'static {
        Cursor::new(self.body)
    }
}
