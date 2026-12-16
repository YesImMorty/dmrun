use ascii::AsciiString;

use std::io::Error as IoError;
use std::io::Result as IoResult;
use std::io::{BufReader, BufWriter, ErrorKind};

use std::net::SocketAddr;
use std::str::FromStr;

use crate::common::{HTTPVersion, Method};
use crate::util::{read_crlf_line, RefinedTcpStream};
use crate::util::{SequentialReader, SequentialReaderBuilder, SequentialWriterBuilder};
use crate::Request;

/// A ClientConnection is an object that will store a socket to a client
/// and return Request objects.
pub struct ClientConnection {
    tcp: Option<std::sync::Arc<std::net::TcpStream>>,
    // address of the client
    remote_addr: IoResult<Option<SocketAddr>>,

    // sequence of Readers to the stream, so that the data is not read in
    //  the wrong order
    source: SequentialReaderBuilder<BufReader<RefinedTcpStream>>,

    // sequence of Writers to the stream, to avoid writing response #2 before
    //  response #1
    sink: SequentialWriterBuilder<BufWriter<RefinedTcpStream>>,

    // Reader to read the next header from
    next_header_source: SequentialReader<BufReader<RefinedTcpStream>>,

    // set to true if we know that the previous request is the last one
    no_more_requests: bool,

    // true if the connection goes through SSL
    secure: bool,
    body_limit: fn(&Method, &str) -> Option<usize>,
}

/// Error that can happen when reading a request.
#[derive(Debug)]
enum ReadError {
    WrongRequestLine,
    WrongHeader(HTTPVersion),
    BodyTooLarge(HTTPVersion),
    /// the client sent an unrecognized `Expect` header
    ExpectationFailed(HTTPVersion),
    ReadIoError(IoError),
}

impl ClientConnection {
    /// Creates a new `ClientConnection` that takes ownership of the `TcpStream`.
    pub fn new(
        write_socket: RefinedTcpStream,
        mut read_socket: RefinedTcpStream,
        body_limit: fn(&Method, &str) -> Option<usize>,
    ) -> ClientConnection {
        let remote_addr = read_socket.peer_addr();
        let secure = read_socket.secure();

        let mut source = SequentialReaderBuilder::new(BufReader::with_capacity(1024, read_socket));
        let first_header = source.next().unwrap();

        ClientConnection {
            tcp: write_socket.tcp(),
            source,
            sink: SequentialWriterBuilder::new(BufWriter::with_capacity(1024, write_socket)),
            remote_addr,
            next_header_source: first_header,
            no_more_requests: false,
            secure,
            body_limit,
        }
    }

    /// true if the connection is HTTPS
    pub fn secure(&self) -> bool {
        self.secure
    }

    fn read_next_line(&mut self, remaining: &mut usize) -> IoResult<AsciiString> {
        const MAX_LINE: usize = 16 << 10;
        let line = read_crlf_line(&mut self.next_header_source, (*remaining).min(MAX_LINE))?;
        *remaining -= line.len() + 2;
        AsciiString::from_ascii(line)
            .map_err(|_| IoError::new(ErrorKind::InvalidData, "header is not ASCII"))
    }

    /// Reads a request from the stream.
    /// Blocks until the header has been read.
    fn read(&mut self) -> Result<Request, ReadError> {
        let mut remaining = 64 << 10;
        let (method, path, version, headers) = {
            // reading the request line
            let (method, path, version) = {
                let line = self.read_next_line(&mut remaining).map_err(|error| {
                    if error.kind() == ErrorKind::InvalidData { ReadError::WrongRequestLine }
                    else { ReadError::ReadIoError(error) }
                })?;

                parse_request_line(
                    line.as_str().trim(), // TODO: remove this conversion
                )?
            };

            // getting all headers
            let headers = {
                let mut headers = Vec::new();
                loop {
                    let line = self.read_next_line(&mut remaining).map_err(|error| {
                        if error.kind() == ErrorKind::InvalidData { ReadError::WrongHeader(version.clone()) }
                        else { ReadError::ReadIoError(error) }
                    })?;

                    if line.is_empty() {
                        break;
                    };
                    headers.push(match FromStr::from_str(line.as_str().trim()) {
                        // TODO: remove this conversion
                        Ok(h) => h,
                        _ => return Err(ReadError::WrongHeader(version)),
                    });
                }

                headers
            };

            (method, path, version, headers)
        };

        // building the writer for the request
        let writer = self.sink.next().unwrap();

        // follow-up for next potential request
        let mut data_source = self.source.next().unwrap();
        std::mem::swap(&mut self.next_header_source, &mut data_source);

        let remote_addr = match &self.remote_addr {
            Ok(addr) => *addr,
            Err(err) => {
                return Err(ReadError::ReadIoError(std::io::Error::new(
                    err.kind(),
                    err.to_string(),
                )));
            }
        };

        // building the next reader
        let limit = (self.body_limit)(&method, &path);
        let request = crate::request::new_request(
            self.secure,
            method,
            path,
            version.clone(),
            headers,
            remote_addr,
            data_source,
            writer,
            SequentialReader::abandon,
            limit,
        )
        .map_err(|e| {
            use crate::request;
            match e {
                request::RequestCreationError::CreationIoError(e) => ReadError::ReadIoError(e),
                request::RequestCreationError::InvalidBody => ReadError::WrongHeader(version),
                request::RequestCreationError::BodyTooLarge => ReadError::BodyTooLarge(version),
                request::RequestCreationError::ExpectationFailed => {
                    ReadError::ExpectationFailed(version)
                }
            }
        })?;

        // return the request
        Ok(request)
    }
}

impl Iterator for ClientConnection {
    type Item = Request;

    /// Blocks until the next Request is available.
    /// Returns None when no new Requests will come from the client.
    fn next(&mut self) -> Option<Request> {
        use crate::{Response, StatusCode};

        // the client sent a "connection: close" header in this previous request
        //  or is using HTTP 1.0, meaning that no new request will come
        if self.no_more_requests {
            return None;
        }

        loop {
            let mut rq = match self.read() {
                Err(ReadError::WrongRequestLine) => {
                    let mut writer = self.sink.next().unwrap();
                    let response = Response::new_empty(StatusCode(400));
                    response
                        .raw_print(&mut writer, HTTPVersion(1, 1), &[], false, None)
                        .ok();
                    let _ = std::io::Write::flush(&mut writer);
                    drop(writer);
                    if let Some(tcp) = self.tcp.take() {
                        let _ = tcp.shutdown(std::net::Shutdown::Write);
                    }
                    return None; // we don't know where the next request would start,
                                 // se we have to close
                }

                Err(ReadError::WrongHeader(ver)) => {
                    let mut writer = self.sink.next().unwrap();
                    let response = Response::new_empty(StatusCode(400));
                    response.raw_print(&mut writer, ver, &[], false, None).ok();
                    let _ = std::io::Write::flush(&mut writer);
                    drop(writer);
                    if let Some(tcp) = self.tcp.take() {
                        let _ = tcp.shutdown(std::net::Shutdown::Write);
                    }
                    return None; // we don't know where the next request would start,
                                 // se we have to close
                }

                Err(ReadError::ReadIoError(ref err)) if err.kind() == ErrorKind::TimedOut => {
                    // request timeout
                    let mut writer = self.sink.next().unwrap();
                    let response = Response::new_empty(StatusCode(408));
                    response
                        .raw_print(&mut writer, HTTPVersion(1, 1), &[], false, None)
                        .ok();
                    let _ = std::io::Write::flush(&mut writer);
                    drop(writer);
                    if let Some(tcp) = self.tcp.take() {
                        let _ = tcp.shutdown(std::net::Shutdown::Write);
                    }
                    return None; // closing the connection
                }

                Err(ReadError::BodyTooLarge(ver)) => {
                    let mut writer = self.sink.next().unwrap();
                    let response = Response::new_empty(StatusCode(413));
                    response.raw_print(&mut writer, ver, &[], false, None).ok();
                    let _ = std::io::Write::flush(&mut writer);
                    drop(writer);
                    if let Some(tcp) = self.tcp.take() {
                        let _ = tcp.shutdown(std::net::Shutdown::Write);
                    }
                    return None;
                }

                Err(ReadError::ExpectationFailed(ver)) => {
                    let writer = self.sink.next().unwrap();
                    let response = Response::new_empty(StatusCode(417));
                    response.raw_print(writer, ver, &[], true, None).ok();
                    return None; // TODO: should be recoverable, but needs handling in case of body
                }

                Err(ReadError::ReadIoError(_)) => return None,

                Ok(rq) => rq,
            };

            // checking HTTP version
            if *rq.http_version() > (1, 1) {
                let writer = self.sink.next().unwrap();
                let response = Response::from_string(
                    "This server only supports HTTP versions 1.0 and 1.1".to_owned(),
                )
                .with_status_code(StatusCode(505));
                response
                    .raw_print(writer, HTTPVersion(1, 1), &[], false, None)
                    .ok();
                continue;
            }

            // updating the status of the connection
            let connection_header = rq
                .headers()
                .iter()
                .find(|h| h.field.equiv("Connection"))
                .map(|h| h.value.as_str());

            let has_token = |token| connection_header.is_some_and(|value| {
                value.split(',').any(|field| field.trim().eq_ignore_ascii_case(token))
            });
            self.no_more_requests = has_token("close") || has_token("upgrade")
                || (*rq.http_version() == HTTPVersion(1, 0) && !has_token("keep-alive"));

            if has_token("upgrade") { rq.upgrade_socket = self.tcp.take(); }
            return Some(rq);
        }
    }
}

impl Drop for ClientConnection {
    fn drop(&mut self) {
        // `self.source` is dropped alongside `ClientConnection`, so no
        // subsequent reader can ever wait on `next_header_source`. Abandon
        // it immediately so upgraded/closed connections do not block the
        // TaskPool worker thread waiting for the active request reader.
        self.next_header_source.abandon();
    }
}

/// Parses a "HTTP/1.1" string.
fn parse_http_version(version: &str) -> Result<HTTPVersion, ReadError> {
    let (major, minor) = match version {
        "HTTP/0.9" => (0, 9),
        "HTTP/1.0" => (1, 0),
        "HTTP/1.1" => (1, 1),
        "HTTP/2.0" => (2, 0),
        "HTTP/3.0" => (3, 0),
        _ => return Err(ReadError::WrongRequestLine),
    };

    Ok(HTTPVersion(major, minor))
}

/// Parses the request line of the request.
/// eg. GET / HTTP/1.1
fn parse_request_line(line: &str) -> Result<(Method, String, HTTPVersion), ReadError> {
    let mut parts = line.split(' ');

    let method = parts.next().and_then(|w| w.parse().ok());
    let path = parts.next().map(ToOwned::to_owned);
    let version = parts.next().and_then(|w| parse_http_version(w).ok());

    method
        .and_then(|method| Some((method, path?, version?)))
        .ok_or(ReadError::WrongRequestLine)
}

#[cfg(test)]
mod test {
    #[test]
    fn test_parse_request_line() {
        let (method, path, ver) = super::parse_request_line("GET /hello HTTP/1.1").unwrap();

        assert!(method == crate::Method::Get);
        assert!(path == "/hello");
        assert!(ver == crate::common::HTTPVersion(1, 1));

        assert!(super::parse_request_line("GET /hello").is_err());
        assert!(super::parse_request_line("qsd qsd qsd").is_err());
    }
}
