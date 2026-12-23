use std::ffi::c_void;

use windows::{
    Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
        WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    },
    core::{PCWSTR, w},
};

use crate::platform::wide;

const TIMEOUT_MS: i32 = 20_000;
const CHUNK: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum HttpError {
    Status(u32),
    TooLarge,
    Cancelled,
    Connection,
}

impl From<windows::core::Error> for HttpError {
    fn from(_: windows::core::Error) -> Self {
        Self::Connection
    }
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, HttpError> {
        if raw.is_null() {
            Err(HttpError::Connection)
        } else {
            Ok(Self(raw))
        }
    }

    fn number(&self, what: u32) -> Option<u32> {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: `size` states the real size of `value`.
        unsafe {
            WinHttpQueryHeaders(
                self.0,
                what | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut value).cast()),
                &mut size,
                std::ptr::null_mut(),
            )
        }
        .ok()?;
        Some(value)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: The handle is valid and closed exactly once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub fn get(
    url: &str,
    limit: usize,
    mut progress: impl FnMut(usize, Option<usize>) -> bool,
) -> Result<Vec<u8>, HttpError> {
    let plain_allowed = cfg!(any(test, feature = "ui-driver"));
    let (rest, flags, default_port) = match url.strip_prefix("https://") {
        Some(rest) => (rest, WINHTTP_FLAG_SECURE, 443),
        None if plain_allowed => (
            url.strip_prefix("http://").ok_or(HttpError::Connection)?,
            WINHTTP_OPEN_REQUEST_FLAGS(0),
            80,
        ),
        None => return Err(HttpError::Connection),
    };
    let (server, path) = rest.split_once('/').ok_or(HttpError::Connection)?;
    let (host, port) = match server.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| HttpError::Connection)?),
        None => (server, default_port),
    };
    let (host, path) = (wide(host), wide(format!("/{path}")));

    // SAFETY: All strings outlive the calls, and `Handle` closes request, connection and session in that order.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("PassLocker"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)?;
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;

        match request.number(WINHTTP_QUERY_STATUS_CODE) {
            Some(200) => {}
            Some(status) => return Err(HttpError::Status(status)),
            None => return Err(HttpError::Connection),
        }
        let expected = request
            .number(WINHTTP_QUERY_CONTENT_LENGTH)
            .map(|length| length as usize);
        if expected.is_some_and(|length| length > limit) {
            return Err(HttpError::TooLarge);
        }

        let mut body = Vec::with_capacity(expected.unwrap_or(0));
        let mut chunk = vec![0u8; CHUNK];
        loop {
            if !progress(body.len(), expected) {
                return Err(HttpError::Cancelled);
            }
            let mut read = 0;
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                CHUNK as u32,
                &mut read,
            )?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > limit {
                return Err(HttpError::TooLarge);
            }
        }
        if expected.is_some_and(|length| length != body.len()) {
            return Err(HttpError::Connection);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    use super::*;

    fn serve() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request: Vec<String> = BufReader::new(&stream)
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let Some(path) = request.first().and_then(|line| line.split(' ').nth(1)) else {
                    continue;
                };
                let answer = match path {
                    "/moved" => "302 Found\r\nLocation: /file\r\nContent-Length: 0\r\n\r\n",
                    "/file" => "200 OK\r\nContent-Length: 5\r\n\r\nhello",
                    "/cut-off" => "200 OK\r\nContent-Length: 50\r\n\r\nhello",
                    _ => "404 Not Found\r\nContent-Length: 0\r\n\r\n",
                };
                let answer = answer.replacen("\r\n", "\r\nConnection: close\r\n", 1);
                let _ = write!(stream, "HTTP/1.1 {answer}");
            }
        });
        address
    }

    #[test]
    fn downloads_follow_redirects_and_reject_anything_incomplete() {
        let server = serve();
        let get = |path: &str, limit| get(&format!("{server}{path}"), limit, |_, _| true);
        assert_eq!(get("/file", 5).unwrap(), b"hello");
        assert_eq!(get("/moved", 5).unwrap(), b"hello");
        assert_eq!(get("/file", 4), Err(HttpError::TooLarge));
        assert_eq!(get("/missing", 5), Err(HttpError::Status(404)));
        assert_eq!(get("/cut-off", 100), Err(HttpError::Connection));
        let cancelled = super::get(&format!("{server}/file"), 5, |_, _| false);
        assert_eq!(cancelled, Err(HttpError::Cancelled));
    }
}
