//! Requests the core wants done. The app performs them and brings the answers back.

/// What the phone has to reach others with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    Offline,
    /// The rider pays for what is downloaded.
    #[default]
    Metered,
    Free,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// A `POST` when present.
    pub body: Option<Vec<u8>>,
    /// How long the whole answer may take. Without it there is time enough for a large file.
    pub timeout_ms: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    /// Zero when the server could not be reached.
    pub status: u16,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Where redirects ended.
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// No connection or a server error: worth another try soon.
    Unreachable,
    /// The service said no, or asks for a human. Leave it alone for a while.
    Refused,
    /// An answer nobody expected, with what was wrong.
    Unexpected(&'static str),
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key == name)?;
        Some(&found.1)
    }

    /// The body of a successful answer.
    pub fn success(&self) -> Result<&[u8], Failure> {
        match self.status {
            200..=299 => Ok(&self.body),
            0 | 500..=599 => Err(Failure::Unreachable),
            401 | 403 | 429 => Err(Failure::Refused),
            _ => Err(Failure::Unexpected("status")),
        }
    }
}

/// Escapes text for a URL query.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                escaped.push(byte.into());
            }
            _ => escaped.push_str(&format!("%{byte:02X}")),
        }
    }
    escaped
}
