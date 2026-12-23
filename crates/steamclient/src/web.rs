//! ISteamHTTP: requests of the game to its servers. Vaporust makes them.

use crate::game::{Bytes, game, give, give_bytes, give_text, read_bytes, read_text};
use crate::layout::{Fp, This};
use crate::protocol::{Http, Reply, Request};
use std::collections::HashMap;
use std::ffi::c_char;
use std::sync::{LazyLock, Mutex};

pub fn find(interface: &str, name: &str) -> Option<Fp> {
    if interface != "ISteamHTTP" {
        return None;
    }
    crate::methods!(name, {
        "CreateHTTPRequest" => create,
        "SetHTTPRequestContextValue" => context,
        "SetHTTPRequestNetworkActivityTimeout" => timeout,
        "SetHTTPRequestAbsoluteTimeoutMS" => timeout_ms,
        "SetHTTPRequestHeaderValue" => header,
        "SetHTTPRequestGetOrPostParameter" => param,
        "SetHTTPRequestRawPostBody" => body,
        "SendHTTPRequest" => send,
        "SendHTTPRequestAndStreamResponse" => send_streamed,
        "GetHTTPResponseHeaderSize" => header_size,
        "GetHTTPResponseHeaderValue" => header_value,
        "GetHTTPResponseBodySize" => body_size,
        "GetHTTPResponseBodyData" => body_data,
        "GetHTTPStreamingResponseBodyData" => body_part,
        "GetHTTPDownloadProgressPct" => progress,
        "GetHTTPRequestWasTimedOut" => timed_out,
        "ReleaseHTTPRequest" => release,
        "SetHTTPRequestUserAgentInfo" | "SetHTTPRequestRequiresVerifiedCertificate" | "DeferHTTPRequest" | "PrioritizeHTTPRequest" | "SetHTTPRequestCookieContainer" => crate::account::yes,
    })
}

const COMPLETED: i32 = 2101;
const HEADERS_HERE: i32 = 2102;
const DATA_HERE: i32 = 2103;

#[derive(Default)]
struct Asked {
    http: Http,
    context: u64,
    sent: bool,
    answer: Option<Answered>,
}

#[derive(Default)]
struct Answered {
    status: i32,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    timed_out: bool,
}

#[derive(Default)]
struct Requests {
    all: HashMap<u32, Asked>,
    last: u32,
}

static REQUESTS: LazyLock<Mutex<Requests>> = LazyLock::new(Mutex::default);

/// Something with a request, None - there is no such one.
fn with<R>(h: u32, f: impl FnOnce(&mut Asked) -> R) -> Option<R> {
    REQUESTS.lock().unwrap_or_else(|e| e.into_inner()).all.get_mut(&h).map(f)
}

/// A change, only before it is sent.
fn change(h: u32, f: impl FnOnce(&mut Asked)) -> bool {
    with(h, |r| (!r.sent).then(|| f(r)).is_some()).unwrap_or(false)
}

fn answer<R>(h: u32, f: impl FnOnce(&Answered) -> R) -> Option<R> {
    with(h, |r| r.answer.as_ref().map(f)).flatten()
}

extern "C" fn create(_: This, method: i32, url: *const c_char) -> u32 {
    let url = read_text(url);
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return 0;
    }
    let mut r = REQUESTS.lock().unwrap_or_else(|e| e.into_inner());
    r.last += 1;
    let h = r.last;
    r.all.insert(h, Asked { http: Http { method, url, ..Default::default() }, ..Default::default() });
    h
}

extern "C" fn context(_: This, h: u32, v: u64) -> bool {
    change(h, |r| r.context = v)
}

extern "C" fn timeout(_: This, h: u32, seconds: u32) -> bool {
    change(h, |r| r.http.timeout_ms = seconds.saturating_mul(1000))
}

extern "C" fn timeout_ms(_: This, h: u32, ms: u32) -> bool {
    change(h, |r| r.http.timeout_ms = ms)
}

extern "C" fn header(_: This, h: u32, name: *const c_char, value: *const c_char) -> bool {
    change(h, |r| r.http.headers.push((read_text(name), read_text(value))))
}

extern "C" fn param(_: This, h: u32, name: *const c_char, value: *const c_char) -> bool {
    change(h, |r| r.http.params.push((read_text(name), read_text(value))))
}

extern "C" fn body(_: This, h: u32, kind: *const c_char, data: *const u8, len: u32) -> bool {
    change(h, |r| {
        r.http.content_type = Some(read_text(kind));
        r.http.body = read_bytes(data, len as usize).to_vec();
    })
}

extern "C" fn send(_: This, h: u32, call: *mut u64) -> bool {
    start(h, call, false)
}

extern "C" fn send_streamed(_: This, h: u32, call: *mut u64) -> bool {
    start(h, call, true)
}

fn start(h: u32, to: *mut u64, streamed: bool) -> bool {
    let mut request = None;
    change(h, |r| {
        r.sent = true;
        request = Some((r.http.clone(), r.context));
    });
    let Some((http, context)) = request else { return false };
    let call = game().new_call();
    give(to, call);
    crate::pipe::ask_later(Request::Http(http), move |r| {
        let a = match r {
            Some(Reply::Http { status, headers, body, timed_out }) => Answered { status, headers, body, timed_out },
            _ => Answered::default(),
        };
        let (status, len) = (a.status, a.body.len() as u32);
        with(h, |r| r.answer = Some(a));
        let done = Bytes::new(32).u32(0, h).u64(8, context).flag(16, status != 0).i32(20, status).u32(24, len).done();
        let mut g = game();
        if streamed && status != 0 {
            g.post(HEADERS_HERE, Bytes::new(16).u32(0, h).u64(8, context).done());
            g.post(DATA_HERE, Bytes::new(24).u32(0, h).u64(8, context).u32(20, len).done());
        }
        g.answer(call, COMPLETED, done.clone());
        // Games listen for it as a message, too.
        g.post(COMPLETED, done);
    });
    true
}

fn header_of(h: u32, name: *const c_char) -> Option<String> {
    let name = read_text(name);
    answer(h, |a| a.headers.iter().find(|x| x.0.eq_ignore_ascii_case(&name)).map(|x| x.1.clone())).flatten()
}

extern "C" fn header_size(_: This, h: u32, name: *const c_char, size: *mut u32) -> bool {
    header_of(h, name).map(|v| give(size, v.len() as u32 + 1)).is_some()
}

extern "C" fn header_value(_: This, h: u32, name: *const c_char, to: *mut c_char, room: u32) -> bool {
    header_of(h, name).is_some_and(|v| v.len() < room as usize && give_text(to, room as usize, &v) > 0)
}

extern "C" fn body_size(_: This, h: u32, size: *mut u32) -> bool {
    answer(h, |a| give(size, a.body.len() as u32)).is_some()
}

extern "C" fn body_data(this: This, h: u32, to: *mut u8, size: u32) -> bool {
    body_part(this, h, 0, to, size)
}

extern "C" fn body_part(_: This, h: u32, from: u32, to: *mut u8, size: u32) -> bool {
    let (from, size) = (from as usize, size as usize);
    answer(h, |a| a.body.get(from..from + size).is_some_and(|d| give_bytes(to, size, d))).unwrap_or(false)
}

extern "C" fn progress(_: This, h: u32, percent: *mut f32) -> bool {
    with(h, |r| give(percent, if r.answer.is_some() { 100.0 } else { 0.0 })).is_some()
}

extern "C" fn timed_out(_: This, h: u32, to: *mut bool) -> bool {
    answer(h, |a| give(to, a.timed_out)).is_some()
}

extern "C" fn release(_: This, h: u32) -> bool {
    REQUESTS.lock().unwrap_or_else(|e| e.into_inner()).all.remove(&h).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    #[test]
    fn a_request_and_its_answer() {
        let this = null_mut();
        assert_eq!(create(this, 1, c"file:///c:/x".as_ptr()), 0);
        let h = create(this, 1, c"https://example.com/".as_ptr());
        assert!(header(this, h, c"A".as_ptr(), c"b".as_ptr()));
        let mut n = 0;
        assert!(!body_size(this, h, &mut n), "nothing yet");
        with(h, |r| {
            r.sent = true;
            r.answer = Some(Answered { status: 200, headers: vec![("Content-Type".into(), "text/plain".into())], body: b"hello".to_vec(), timed_out: false });
        });
        assert!(!header(this, h, c"A".as_ptr(), c"b".as_ptr()), "too late");
        assert!(header_size(this, h, c"content-type".as_ptr(), &mut n) && n == 11);
        let mut to = [0_u8; 5];
        assert!(body_part(this, h, 3, to.as_mut_ptr(), 2) && &to[..2] == b"lo");
        assert!(!body_part(this, h, 4, to.as_mut_ptr(), 2) && !body_part(this, h, u32::MAX, to.as_mut_ptr(), u32::MAX));
        assert!(body_data(this, h, to.as_mut_ptr(), 5) && &to == b"hello");
        assert!(release(this, h) && !release(this, h));
    }
}
