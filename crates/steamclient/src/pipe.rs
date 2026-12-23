//! Questions to Vaporust over its named pipe.

use crate::protocol::{ENV_IPC, Envelope, Reply, Request};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Vaporust hands over downloads of up to 64 MB, in base64 a third longer.
const LONGEST: u64 = 96 << 20;
/// Between two connections the pipe is away for a moment.
const PATIENCE: Duration = Duration::from_secs(3);
const FILE_NOT_FOUND: i32 = 2;
const PIPE_BUSY: i32 = 231;

/// The pipe and the token. None - this process was not started by Vaporust.
pub fn target() -> Option<&'static (String, String)> {
    static TARGET: OnceLock<Option<(String, String)>> = OnceLock::new();
    TARGET.get_or_init(|| std::env::var(ENV_IPC).ok().as_deref().and_then(parse)).as_ref()
}

/// Only a pipe of this computer: any other path would be opened (and written to) as a file.
fn parse(v: &str) -> Option<(String, String)> {
    let (pipe, token) = v.split_once('|')?;
    (pipe.starts_with(r"\\.\pipe\") && !token.is_empty()).then(|| (pipe.into(), token.into()))
}

/// None - Vaporust is closed or could not answer.
pub fn ask(req: Request) -> Option<Reply> {
    let (pipe, token) = target()?;
    let started = Instant::now();
    let file = loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(pipe) {
            Ok(f) => break f,
            Err(e) if started.elapsed() < PATIENCE && matches!(e.raw_os_error(), Some(PIPE_BUSY | FILE_NOT_FOUND)) => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => {
                crate::note!("no pipe: {e}");
                return None;
            }
        }
    };
    match talk(&file, token, req) {
        Ok(Reply::Err { message }) => {
            crate::note!("refused: {message}");
            None
        }
        Ok(r) => Some(r),
        Err(e) => {
            crate::note!("pipe: {e}");
            None
        }
    }
}

fn talk<S: Read + Write + Copy>(mut to: S, token: &str, req: Request) -> std::io::Result<Reply> {
    let mut line = serde_json::to_vec(&Envelope { token: token.into(), pid: std::process::id(), req })?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()?;
    line.clear();
    BufReader::new(to.take(LONGEST)).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_slice(&line)?)
}

/// The same in the background; `then` gets the answer.
pub fn ask_later(req: Request, then: impl FnOnce(Option<Reply>) + Send + 'static) {
    let _ = std::thread::Builder::new().name("vaporust".into()).spawn(move || then(ask(req)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Sends `left` letters without a single end of a line.
    struct Endless(Cell<u64>);

    impl Read for &Endless {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = (buf.len() as u64).min(self.0.get());
            self.0.set(self.0.get() - n);
            buf[..n as usize].fill(b'a');
            Ok(n as usize)
        }
    }

    impl Write for &Endless {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_answer_without_an_end_is_cut() {
        let pipe = Endless(Cell::new(LONGEST + (4 << 20)));
        assert!(talk(&pipe, "t", Request::Poll).is_err());
        assert!(pipe.0.get() >= 3 << 20, "read more than allowed");
    }

    #[test]
    fn only_a_pipe_of_this_computer() {
        assert_eq!(parse(r"\\.\pipe\vaporust-1|abc"), Some((r"\\.\pipe\vaporust-1".into(), "abc".into())));
        for bad in ["", r"\\.\pipe\x", r"\\.\pipe\x|", r"C:\file|abc", r"\\server\pipe\x|abc"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
