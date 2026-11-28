use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(crate) struct Request {
    pub line: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

pub(crate) struct Reply {
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    body: Vec<u8>,
}

impl Reply {
    pub(crate) fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: vec![],
            body: body.into(),
        }
    }

    pub(crate) fn header(mut self, name: &'static str, value: &'static str) -> Self {
        self.headers.push((name, value));
        self
    }
}

pub(crate) fn serve(replies: Vec<Reply>) -> (String, JoinHandle<Vec<Request>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let thread = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let timeout = Duration::from_secs(10);
                let end = Instant::now() + timeout;
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < end =>
                        {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(e) => {
                            panic!("Fake provider did not receive its expected request ({e})")
                        }
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(timeout)).unwrap();
                stream.set_write_timeout(Some(timeout)).unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim_end().to_owned();
                let mut headers = BTreeMap::new();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                        break;
                    }
                    let (name, value) = header.split_once(':').unwrap();
                    headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
                }
                let length = headers
                    .get("content-length")
                    .map_or(0, |n| n.parse().unwrap());
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();

                write!(
                    stream,
                    "HTTP/1.1 {} Fake\r\nConnection: close\r\n",
                    reply.status
                )
                .unwrap();
                if !reply
                    .headers
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("transfer-encoding"))
                {
                    write!(stream, "Content-Length: {}\r\n", reply.body.len()).unwrap();
                }
                for (name, value) in reply.headers {
                    write!(stream, "{name}: {value}\r\n").unwrap();
                }
                stream.write_all(b"\r\n").unwrap();
                stream.write_all(&reply.body).unwrap();
                Request {
                    line,
                    headers,
                    body,
                }
            })
            .collect()
    });
    (url, thread)
}

pub(crate) const JOB_ID: &str = "a6dc6c6e20acda010fe14d71f180658f2896ed9b4ec25aa99a6ff06c796987c4";

pub(crate) fn started() -> Reply {
    Reply::new(202, format!(r#"{{"id":"{JOB_ID}"}}"#))
}

pub(crate) fn part<'a>(request: &'a Request, name: &str) -> Option<&'a [u8]> {
    let boundary = request.headers["content-type"].split_once("boundary=")?.1;
    let marker = format!("name=\"{name}\"");
    let position = request
        .body
        .windows(marker.len())
        .position(|chunk| chunk == marker.as_bytes())?
        + marker.len();
    let rest = &request.body[position..];
    let start = rest.windows(4).position(|chunk| chunk == b"\r\n\r\n")? + 4;
    let end_marker = format!("\r\n--{boundary}");
    let end = rest[start..]
        .windows(end_marker.len())
        .position(|chunk| chunk == end_marker.as_bytes())?
        + start;
    Some(&rest[start..end])
}
