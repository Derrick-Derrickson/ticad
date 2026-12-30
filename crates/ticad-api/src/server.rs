//! The listener: both encodings, one service thread per connection.

use crate::json::{self, Hello};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;
use ticad_dsl::serve::ServeState;
use ticad_engine::handle::EngineHandle;

/// Longest JSON request line.
pub const MAX_REQUEST_BYTES: usize = 16 << 20;

/// A new random session token: 32 hexadecimal digits from the operating system's generator.
pub fn session_token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

struct Server {
    handle: Arc<EngineHandle>,
    tl: Arc<ServeState>,
    token: String,
}

/// Accept connections on `listener` forever, answering both tl and JSON requests (see the crate
/// documentation) against the board behind `handle`. JSON clients must send `token`.
///
/// Fails at once for a listener that is not on the loopback interface, or for an empty token.
pub fn serve(listener: TcpListener, handle: Arc<EngineHandle>, tl: Arc<ServeState>, token: String) -> io::Result<()> {
    if !listener.local_addr()?.ip().is_loopback() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the API listens on the loopback interface only"));
    }
    if token.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the API token is empty"));
    }
    let server = Arc::new(Server { handle, tl, token });
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let server = server.clone();
        // A client that goes away ends its own connection only.
        std::thread::spawn(move || {
            let _ = connection(&server, &stream);
        });
    }
    Ok(())
}

fn connection(server: &Server, stream: &TcpStream) -> io::Result<()> {
    let mut input = BufReader::new(stream);
    // The first byte that is not white space tells the encoding. What is read on the way is kept:
    // it is part of a tl script.
    let mut head = Vec::new();
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        match buf.iter().position(|b| !b.is_ascii_whitespace()) {
            Some(i) if buf[i] == b'{' => {
                input.consume(i);
                return json_session(server, stream, input);
            }
            Some(_) => break,
            None => {
                let n = buf.len();
                head.extend_from_slice(buf);
                input.consume(n);
            }
        }
    }
    input.read_to_end(&mut head)?;
    let Ok(text) = String::from_utf8(head) else { return Ok(()) };
    let mut target: &EngineHandle = &server.handle;
    let out = ticad_dsl::serve::handle(&mut target, &server.tl, &text);
    let mut stream = stream;
    stream.write_all(out.as_bytes())
}

fn json_session(server: &Server, stream: &TcpStream, mut input: BufReader<&TcpStream>) -> io::Result<()> {
    let mut output = stream;
    let mut accepted = false;
    let mut line = Vec::new();
    // The connection's commit group. However the connection ends, dropping it aborts it.
    let mut group = None;
    while let Some(fits) = read_line(&mut input, &mut line)? {
        let reply = if !fits {
            json::error(&serde_json::Value::Null, format!("a request is no longer than {MAX_REQUEST_BYTES} bytes"))
        } else if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        } else if accepted {
            json::answer(&server.handle, &mut group, &line)
        } else {
            match json::hello(&line, &server.token) {
                Hello::Accepted(greeting) => {
                    accepted = true;
                    greeting
                }
                Hello::Retry(reply) => reply,
                Hello::Refused(reply) => {
                    output.write_all(format!("{reply}\n").as_bytes())?;
                    return close(stream, input);
                }
            }
        };
        output.write_all(format!("{reply}\n").as_bytes())?;
    }
    Ok(())
}

/// Close after a last reply. What the client had already sent is read and dropped first, for a
/// short time: closing a socket with unread input resets it, which can lose the reply.
fn close(stream: &TcpStream, input: BufReader<&TcpStream>) -> io::Result<()> {
    stream.shutdown(Shutdown::Write)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    io::copy(&mut input.take(MAX_REQUEST_BYTES as u64), &mut io::sink())?;
    Ok(())
}

/// Read the next line into `line`. `Some(false)` for a line longer than the limit, which is
/// dropped up to its end; `None` at the end of the input.
fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Option<bool>> {
    line.clear();
    let mut fits = true;
    let mut any = false;
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            return Ok(any.then_some(fits));
        }
        any = true;
        let end = buf.iter().position(|b| *b == b'\n');
        let part = &buf[..end.unwrap_or(buf.len())];
        fits = fits && line.len() + part.len() <= MAX_REQUEST_BYTES;
        if fits {
            line.extend_from_slice(part);
        } else {
            line.clear();
        }
        let used = end.map_or(buf.len(), |i| i + 1);
        input.consume(used);
        if end.is_some() {
            return Ok(Some(fits));
        }
    }
}
