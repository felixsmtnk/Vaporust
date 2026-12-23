//! The sound output (WASAPI, shared with other programs). Windows fits our sound to the device and
//! says how much of it was heard: the pictures follow that clock.

use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::Result;

/// Always stereo, 32-bit float.
pub const CHANNELS: usize = 2;
/// Room for 0.2 s, in 100 ns.
const ROOM: i64 = 2_000_000;

pub struct Speaker {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    volume: IAudioStreamVolume,
    room: u32,
    /// Ticks of the clock in a second.
    ticks: f64,
    pub rate: u32,
}

impl Speaker {
    pub fn new(rate: u32) -> Result<Speaker> {
        const BLOCK: u16 = CHANNELS as u16 * 4;
        // SAFETY: calls of COM objects made here; the format lives through the call.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IAudioClient = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
                nChannels: CHANNELS as u16,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate.saturating_mul(BLOCK as u32),
                nBlockAlign: BLOCK,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, ROOM, 0, &format, None)?;
            let clock: IAudioClock = client.GetService()?;
            Ok(Speaker { render: client.GetService()?, volume: client.GetService()?, room: client.GetBufferSize()?, ticks: clock.GetFrequency()?.max(1) as f64, clock, client, rate })
        }
    }

    /// Moments of sound written but not heard yet.
    pub fn queued(&self) -> Result<usize> {
        // SAFETY: a plain query.
        unsafe { self.client.GetCurrentPadding().map(|n| n as usize) }
    }

    /// Moments that fit now.
    pub fn free(&self) -> Result<usize> {
        Ok((self.room as usize).saturating_sub(self.queued()?))
    }

    /// Write whole moments, not more than `free`.
    pub fn write(&self, sound: &[f32]) -> Result<()> {
        let moments = sound.len() / CHANNELS;
        if moments == 0 {
            return Ok(());
        }
        // SAFETY: GetBuffer gives room for that many moments of our format.
        unsafe {
            let p = self.render.GetBuffer(moments as u32)?;
            std::ptr::copy_nonoverlapping(sound.as_ptr().cast::<u8>(), p, moments * CHANNELS * 4);
            self.render.ReleaseBuffer(moments as u32, 0)
        }
    }

    /// Seconds heard since the start or the last `reset`.
    pub fn heard(&self) -> Result<f64> {
        let mut at = 0;
        // SAFETY: a plain query.
        unsafe { self.clock.GetPosition(&mut at, None)? };
        Ok(at as f64 / self.ticks)
    }

    pub fn run(&self, on: bool) -> Result<()> {
        // SAFETY: calls without data.
        unsafe { if on { self.client.Start() } else { self.client.Stop() } }
    }

    /// Drop what is queued; the clock starts from zero.
    pub fn reset(&self) -> Result<()> {
        self.run(false)?;
        // SAFETY: a call without data.
        unsafe { self.client.Reset() }
    }

    pub fn set_volume(&self, v: f32) -> Result<()> {
        // SAFETY: one value for each channel.
        unsafe { self.volume.SetAllVolumes(&[v.clamp(0.0, 1.0); CHANNELS]) }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        let _ = self.run(false);
    }
}
