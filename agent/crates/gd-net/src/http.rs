//! The little HTTP the agent speaks besides WebSocket upgrades: one-shot blob
//! GETs and PUTs on `/v1/blob/<token>` (docs/PROTOCOL.md §2 Bulk).

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

pub const MAX_HEAD: usize = 16 * 1024;

/// A stream that first replays bytes already read from it.
pub struct Rewind<S> {
    prefix: Vec<u8>,
    pos: usize,
    inner: S,
}

impl<S> Rewind<S> {
    pub fn new(prefix: Vec<u8>, inner: S) -> Self {
        Self { prefix, pos: 0, inner }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Rewind<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if self.pos < self.prefix.len() {
            let n = (self.prefix.len() - self.pos).min(buf.remaining());
            let start = self.pos;
            buf.put_slice(&self.prefix[start..start + n]);
            self.pos += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Rewind<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// A parsed request head.
#[derive(Debug)]
pub struct Head {
    pub method: String,
    pub path: String,
    pub content_length: Option<u64>,
    pub chunked: bool,
    /// Bytes read past the head (the start of a body).
    pub body_start: Vec<u8>,
}

/// Reads until the end of the request head. Returns the head (if it parsed)
/// and every byte read, so a non-blob request can be replayed.
pub async fn read_head<S: AsyncRead + Unpin>(s: &mut S) -> io::Result<(Option<Head>, Vec<u8>)> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Ok((None, buf));
        }
        buf.extend_from_slice(&chunk[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut req = httparse::Request::new(&mut headers);
        match req.parse(&buf) {
            Ok(httparse::Status::Complete(len)) => {
                let header = |name: &str| {
                    req.headers
                        .iter()
                        .find(|h| h.name.eq_ignore_ascii_case(name))
                        .and_then(|h| std::str::from_utf8(h.value).ok())
                        .map(str::trim)
                };
                let head = Head {
                    method: req.method.unwrap_or("").to_string(),
                    path: req.path.unwrap_or("").to_string(),
                    content_length: header("content-length").and_then(|v| v.parse().ok()),
                    chunked: header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")),
                    body_start: buf[len..].to_vec(),
                };
                return Ok((Some(head), buf));
            }
            Ok(httparse::Status::Partial) if buf.len() < MAX_HEAD => continue,
            _ => return Ok((None, buf)),
        }
    }
}

/// Reads exactly `len` body bytes, `start` included.
pub async fn read_body<S: AsyncRead + Unpin>(
    s: &mut S,
    mut start: Vec<u8>,
    len: u64,
    wait: Duration,
) -> io::Result<Vec<u8>> {
    let len = usize::try_from(len).map_err(|_| io::Error::other("too big"))?;
    if start.len() > len {
        return Err(io::Error::other("more data than Content-Length"));
    }
    start.reserve(len - start.len());
    let mut rest = vec![0u8; len - start.len()];
    tokio::time::timeout(wait, s.read_exact(&mut rest)).await.map_err(|_| io::Error::other("body timed out"))??;
    start.extend_from_slice(&rest);
    Ok(start)
}

pub async fn respond<S: AsyncWrite + Unpin>(s: &mut S, status: u16, mime: &str, body: &[u8]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        422 => "Unprocessable Content",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).await?;
    s.write_all(body).await?;
    s.flush().await?;
    s.shutdown().await
}

pub async fn respond_text<S: AsyncWrite + Unpin>(s: &mut S, status: u16, text: &str) -> io::Result<()> {
    respond(s, status, "text/plain; charset=utf-8", text.as_bytes()).await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[tokio::test]
    async fn head_then_replay() {
        let raw = b"PUT /v1/blob/abc HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhel".to_vec();
        let (mut a, mut b) = tokio::io::duplex(4096);
        a.write_all(&raw).await.unwrap();
        let (head, all) = read_head(&mut b).await.unwrap();
        let head = head.unwrap();
        assert_eq!((head.method.as_str(), head.path.as_str(), head.content_length), ("PUT", "/v1/blob/abc", Some(5)));
        assert_eq!(head.body_start, b"hel");
        a.write_all(b"lo").await.unwrap();
        let body = read_body(&mut b, head.body_start, 5, Duration::from_secs(1)).await.unwrap();
        assert_eq!(body, b"hello");

        let mut r = Rewind::new(all, tokio::io::empty());
        let mut back = Vec::new();
        r.read_to_end(&mut back).await.unwrap();
        assert_eq!(back, raw);
    }
}
