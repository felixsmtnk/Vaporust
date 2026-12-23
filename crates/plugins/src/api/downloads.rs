//! Downloads: `downloads`, the buttons for them (`pause_download`...), and what makes their events.

use super::{Res, api, app, object};
use crate::HostEvent;
use crate::host::{Host, Request, Shared};
use rhai::{Array, Engine};
use std::collections::HashMap;

/// A running or queued download.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DownloadInfo {
    pub app_id: u32,
    pub name: String,
    /// 0 to 1.
    pub progress: f32,
    pub bytes_per_second: u64,
    pub paused: bool,
    /// Waits in the queue.
    pub queued: bool,
    /// "queued", "preparing", "downloading" or "verifying".
    pub phase: &'static str,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

impl DownloadInfo {
    /// A check of files is shown among the downloads, but is none.
    fn is_check(&self) -> bool {
        self.phase == "verifying"
    }
}

/// Ask for something to be done with a download, if it is in a state where that makes sense.
fn act(h: &mut Host, app_id: i64, fits: fn(&DownloadInfo) -> bool, otherwise: &str, r: fn(u32) -> Request) -> Res<()> {
    let id = app(app_id)?;
    let d = h.snapshot.downloads.iter().find(|d| d.app_id == id).ok_or("no download for that game")?;
    if fits(d) { h.act(r(id)) } else { Err(otherwise.into()) }
}

pub(crate) fn register(e: &mut Engine, host: &Shared) {
    api! { e, host;
        "downloads"[DownloadsRead] = |h| -> Array {
            let mut place = 0_u32..;
            Ok(h.snapshot.downloads.iter().map(|d| object! {
                "app_id": d.app_id,
                "name": &d.name,
                "progress": d.progress as f64,
                "bytes_per_second": d.bytes_per_second,
                "paused": d.paused,
                "queued": d.queued,
                "phase": d.phase,
                "bytes_done": d.bytes_done,
                "bytes_total": d.bytes_total,
                "position": if d.queued { place.next() } else { None },
                // A download that failed is not in the list.
                "error": rhai::Dynamic::UNIT,
            }.into()).collect())
        }
        "pause_download"[DownloadsWrite] = |h, app_id: i64| -> () {
            act(h, app_id, |d| !d.queued && !d.is_check(), "only a running download can be paused", Request::PauseDownload)
        }
        "resume_download"[DownloadsWrite] = |h, app_id: i64| -> () { act(h, app_id, |d| d.paused, "that download isn't paused", Request::ResumeDownload) }
        "cancel_download"[DownloadsWrite] = |h, app_id: i64| -> () { act(h, app_id, |d| !d.is_check(), "that's a file check, not a download", Request::CancelDownload) }
        "download_now"[DownloadsWrite] = |h, app_id: i64| -> () { act(h, app_id, |d| d.queued, "that download isn't queued", Request::DownloadNow) }
        "move_download"[DownloadsWrite] = |h, app_id: i64, to: i64| -> () {
            let id = app(app_id)?;
            if !h.snapshot.downloads.iter().any(|d| d.app_id == id && d.queued) {
                return Err("only a queued download can be moved".into());
            }
            h.act(Request::MoveDownload(id, to.max(0) as usize))
        }
    }
}

/// Compares the list of downloads with the one seen before.
#[derive(Debug, Default)]
pub struct DownloadWatch {
    /// Downloads that left the queue, and whether they were paused.
    started: HashMap<u32, bool>,
}

impl DownloadWatch {
    pub fn update(&mut self, now: &[DownloadInfo]) -> Vec<HostEvent> {
        // One that finished or was cancelled is gone from the list.
        self.started.retain(|id, _| now.iter().any(|d| d.app_id == *id && !d.is_check()));
        let mut events = Vec::new();
        for d in now.iter().filter(|d| !d.is_check()) {
            let app_id = d.app_id;
            // A paused one goes back to the queue: it is known already.
            if d.queued && !self.started.contains_key(&app_id) {
                continue;
            }
            events.extend(match self.started.insert(app_id, d.paused) {
                None => Some(HostEvent::DownloadStarted { app_id }),
                Some(false) if d.paused => Some(HostEvent::DownloadPaused { app_id }),
                Some(true) if !d.paused => Some(HostEvent::DownloadResumed { app_id }),
                _ => None,
            });
        }
        events
    }
}
