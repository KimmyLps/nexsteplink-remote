//! A small HTTP/1.1 client for streams that the big one can't use: through a VPN, or on a
//! connection that turns into something else afterwards.

use std::io;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

const MAX_HEAD: u64 = 64 * 1024;

pub(super) struct Http<S> {
    stream: BufReader<S>,
    /// What goes into every request.
    host: String,
    agent: &'static str,
    reusable: bool,
}

pub(super) struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    /// The first header of that name, which has to be in lower case.
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(header, _)| header == name);
        found.map(|(_, value)| value.as_str())
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn odd() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl<S: AsyncRead + AsyncWrite + Unpin> Http<S> {
    pub(super) fn new(stream: S, host: String, agent: &'static str) -> Self {
        Self {
            stream: BufReader::new(stream),
            host,
            agent,
            reusable: true,
        }
    }

    /// Whether another request may follow on this connection.
    pub(super) fn is_reusable(&self) -> bool {
        self.reusable
    }

    /// The connection itself, with what was read from it too early.
    pub(super) fn into_stream(self) -> BufReader<S> {
        self.stream
    }

    /// The caller answers for headers and paths without line breaks.
    pub(super) async fn send(
        &mut self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> io::Result<()> {
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\n",
            self.host, self.agent
        );
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some(body) = body {
            head.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        head.push_str("\r\n");
        // Not reusable until the answer has been read to its end.
        self.reusable = false;
        self.stream.write_all(head.as_bytes()).await?;
        if let Some(body) = body {
            self.stream.write_all(body).await?;
        }
        self.stream.flush().await
    }

    async fn line(&mut self) -> io::Result<String> {
        let mut line = Vec::new();
        let mut limited = (&mut self.stream).take(MAX_HEAD);
        limited.read_until(b'\n', &mut line).await?;
        if line.pop() != Some(b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Ok(String::from_utf8_lossy(&line).into_owned())
    }

    /// Reads up to where the content begins.
    pub(super) async fn head(&mut self) -> io::Result<Answer> {
        loop {
            let first = self.line().await?;
            let mut words = first.split(' ');
            if !words.next().is_some_and(|word| word.starts_with("HTTP/1.")) {
                return Err(odd());
            }
            let status = words.next().and_then(|status| status.parse().ok());
            let status = status.ok_or_else(odd)?;
            let mut headers = Vec::new();
            loop {
                let line = self.line().await?;
                if line.is_empty() {
                    break;
                }
                if headers.len() > 200 {
                    return Err(odd());
                }
                if let Some((name, value)) = line.split_once(':') {
                    headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
                }
            }
            // Only says that the real answer is on its way.
            if (100..200).contains(&status) && status != 101 {
                continue;
            }
            return Ok(Answer {
                status,
                headers,
                body: Vec::new(),
            });
        }
    }

    /// Reads the content that follows `head`, at most `limit` bytes of it.
    pub(super) async fn body(&mut self, answer: &mut Answer, limit: usize) -> io::Result<()> {
        let too_much = || io::Error::from(io::ErrorKind::FileTooLarge);
        let says = |name: &str| answer.header(name).unwrap_or_default().to_ascii_lowercase();
        let mut closes = says("connection").contains("close");
        let length = answer.header("content-length").map(str::to_owned);
        let chunked = says("transfer-encoding").contains("chunked");
        let body = &mut answer.body;
        if matches!(answer.status, 204 | 304) {
        } else if chunked {
            loop {
                let size = self.line().await?;
                let size = size.split(';').next().unwrap_or_default().trim();
                let size = usize::from_str_radix(size, 16).map_err(|_| odd())?;
                if size == 0 {
                    while !self.line().await?.is_empty() {}
                    break;
                }
                if size > limit - body.len() {
                    return Err(too_much());
                }
                let start = body.len();
                body.resize(start + size, 0);
                self.stream.read_exact(&mut body[start..]).await?;
                self.line().await?;
            }
        } else if let Some(length) = length {
            let length: usize = length.parse().map_err(|_| odd())?;
            if length > limit {
                return Err(too_much());
            }
            body.resize(length, 0);
            self.stream.read_exact(body).await?;
        } else {
            closes = true;
            let mut limited = (&mut self.stream).take(limit as u64 + 1);
            limited.read_to_end(body).await?;
            if body.len() > limit {
                return Err(too_much());
            }
        }
        self.reusable = !closes;
        Ok(())
    }

    pub(super) async fn answer(&mut self, limit: usize) -> io::Result<Answer> {
        let mut answer = self.head().await?;
        self.body(&mut answer, limit).await?;
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read(answer: &str) -> (io::Result<Answer>, bool) {
        let (near, mut far) = tokio::io::duplex(4096);
        far.write_all(answer.as_bytes()).await.unwrap();
        let asked = async {
            let mut http = Http::new(near, "h".into(), "a");
            http.send("GET", "/", &[], None).await.unwrap();
            let answer = http.answer(100).await;
            (answer, http.is_reusable())
        };
        let answer = tokio::join!(asked, async {
            let mut request = [0; 512];
            let length = far.read(&mut request).await.unwrap();
            assert!(request[..length].starts_with(b"GET / HTTP/1.1\r\nHost: h\r\n"));
            far.shutdown().await.unwrap();
        });
        answer.0
    }

    #[tokio::test]
    async fn answers_of_every_form() {
        let (answer, again) =
            read("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-A: b\r\n\r\nhello").await;
        let answer = answer.unwrap();
        assert_eq!(
            (answer.text().as_str(), answer.header("x-a")),
            ("hello", Some("b"))
        );
        assert!(again);
        let chunks = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nhel\r\n2;x\r\nlo\r\n0\r\n\r\n";
        assert_eq!(read(chunks).await.0.unwrap().text(), "hello");
        let (answer, again) = read("HTTP/1.0 403 No\r\n\r\nhello").await;
        assert_eq!((answer.unwrap().status, again), (403, false));
        for bad in [
            "HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nfffffffffffffff0\r\n",
            "SSH-2.0-OpenSSH\r\n\r\n",
        ] {
            assert!(read(bad).await.0.is_err(), "{bad}");
        }
    }
}
