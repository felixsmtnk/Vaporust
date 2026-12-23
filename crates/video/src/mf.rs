//! The H.264 and AAC decoders that come with Windows (Media Foundation). A decoder belongs to the
//! thread that made it.

use crate::mp4::MAX_SIDE;
use crate::yuv::Colors;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::core::{Error, GUID, Result};

/// COM and Media Foundation of one thread; must outlive its decoders.
pub struct Session {
    com: bool,
}

impl Session {
    pub fn new() -> Result<Session> {
        // SAFETY: plain system calls; Drop undoes exactly what succeeded.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let started = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
            if started.is_err() && com {
                CoUninitialize();
            }
            started.map(|()| Session { com })
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: see `new`.
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

/// Media Foundation counts time in 100 ns.
const TICKS: f64 = 10_000_000.0;

/// A decoder that keeps refusing data or never stops giving it (a broken video or driver).
fn stuck() -> Error {
    Error::new(MF_E_NOTACCEPTING, "the decoder is stuck")
}

/// A decoder with one input and one output. `F` says what the output looks like.
pub struct Decoder<F> {
    t: IMFTransform,
    /// Kinds of output that suit us, the best one first.
    kinds: &'static [GUID],
    read: fn(&IMFMediaType, &GUID) -> Result<F>,
    pub format: F,
    /// The output is written here again and again.
    sample: IMFSample,
    buffer: IMFMediaBuffer,
}

impl<F> Decoder<F> {
    fn new(class: &GUID, input: &IMFMediaType, kinds: &'static [GUID], read: fn(&IMFMediaType, &GUID) -> Result<F>) -> Result<Self> {
        // SAFETY: calls of COM objects made here; all pointers live through the calls.
        unsafe {
            let t: IMFTransform = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
            t.SetInputType(0, input, 0)?;
            let (format, sample, buffer) = Self::choose(&t, kinds, read)?;
            t.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            t.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Decoder { t, kinds, read, format, sample, buffer })
        }
    }

    /// Agree on the output and make room for it.
    fn choose(t: &IMFTransform, kinds: &[GUID], read: fn(&IMFMediaType, &GUID) -> Result<F>) -> Result<(F, IMFSample, IMFMediaBuffer)> {
        // SAFETY: as in `new`.
        unsafe {
            let offered = (0..64).map_while(|i| t.GetOutputAvailableType(0, i).ok()).filter_map(|m| Some((m.GetGUID(&MF_MT_SUBTYPE).ok()?, m))).collect::<Vec<_>>();
            let (kind, media) = kinds.iter().find_map(|k| offered.iter().find(|o| o.0 == *k)).ok_or_else(|| Error::from(MF_E_INVALIDMEDIATYPE))?;
            let format = read(media, kind)?;
            t.SetOutputType(0, media, 0)?;
            let buffer = MFCreateMemoryBuffer(t.GetOutputStreamInfo(0)?.cbSize.max(4096))?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            Ok((format, sample, buffer))
        }
    }

    /// Decode one sample; what comes out goes to `got` (format, seconds, bytes).
    pub fn feed(&mut self, data: &[u8], pts: f64, dur: f64, got: &mut dyn FnMut(&F, f64, &[u8])) -> Result<()> {
        // SAFETY: the buffer is as long as `data`; it is locked only for the copy.
        let input = unsafe {
            let len = u32::try_from(data.len()).map_err(|_| Error::from(E_INVALIDARG))?;
            let buffer = MFCreateMemoryBuffer(len)?;
            let mut p = std::ptr::null_mut();
            buffer.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buffer)?;
            s.SetSampleTime((pts * TICKS) as i64)?;
            s.SetSampleDuration((dur * TICKS) as i64)?;
            s
        };
        for _ in 0..32 {
            // SAFETY: `input` is a complete sample.
            match unsafe { self.t.ProcessInput(0, &input, 0) } {
                Ok(()) => return self.pull(got),
                Err(e) if e.code() == MF_E_NOTACCEPTING => self.pull(got)?,
                Err(e) => return Err(e),
            }
        }
        self.flush();
        Err(stuck())
    }

    /// Everything still inside the decoder (the end of the video).
    pub fn finish(&mut self, got: &mut dyn FnMut(&F, f64, &[u8])) -> Result<()> {
        // SAFETY: messages without data.
        unsafe {
            self.t.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
            self.pull(got)?;
            self.t.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
        }
    }

    /// Forget everything given so far (a seek).
    pub fn flush(&mut self) {
        // SAFETY: a message without data.
        let _ = unsafe { self.t.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0) };
    }

    fn pull(&mut self, got: &mut dyn FnMut(&F, f64, &[u8])) -> Result<()> {
        for _ in 0..256 {
            // SAFETY: `out` holds its own reference to our sample, given back below. The bytes are read
            // while the buffer is locked and are as many as it says.
            unsafe {
                self.buffer.SetCurrentLength(0)?;
                let mut out = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(Some(self.sample.clone())), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
                let mut status = 0;
                let done = self.t.ProcessOutput(0, &mut out, &mut status);
                let [mut out] = out;
                ManuallyDrop::drop(&mut out.pSample);
                ManuallyDrop::drop(&mut out.pEvents);
                match done {
                    Ok(()) => {
                        let pts = self.sample.GetSampleTime().unwrap_or(0) as f64 / TICKS;
                        let (mut p, mut len) = (std::ptr::null_mut(), 0);
                        self.buffer.Lock(&mut p, None, Some(&mut len))?;
                        if !p.is_null() && len > 0 {
                            got(&self.format, pts, std::slice::from_raw_parts(p, len as usize));
                        }
                        self.buffer.Unlock()?;
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => (self.format, self.sample, self.buffer) = Self::choose(&self.t, self.kinds, self.read)?,
                    Err(e) => return Err(e),
                }
            }
        }
        Err(stuck())
    }
}

/// How a decoded picture lies in memory (NV12).
#[derive(Debug, Clone, Copy)]
pub struct Picture {
    pub stride: usize,
    /// Rows of brightness, with the ones added to fill the last block.
    pub rows: usize,
    pub colors: Colors,
}

pub fn video(width: u32, height: u32) -> Result<Decoder<Picture>> {
    // SAFETY: values of a media type made here.
    let input = unsafe {
        let m = MFCreateMediaType()?;
        m.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        m.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        m.SetUINT64(&MF_MT_FRAME_SIZE, (width as u64) << 32 | height as u64)?;
        m.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        m
    };
    Decoder::new(&CLSID_MSH264DecoderMFT, &input, &[MFVideoFormat_NV12], |m, _| {
        // SAFETY: reading values of a media type.
        unsafe {
            let size = m.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, rows) = ((size >> 32) as u32, size as u32);
            let stride = m.GetUINT32(&MF_MT_DEFAULT_STRIDE).ok().filter(|s| (width..=MAX_SIDE * 2).contains(s)).unwrap_or(width);
            if !(1..=MAX_SIDE * 2).contains(&width) || !(1..=MAX_SIDE * 2).contains(&rows) {
                return Err(E_INVALIDARG.into());
            }
            let said = |key, a: i32, b: i32, or: bool| m.GetUINT32(key).ok().filter(|v| [a, b].contains(&(*v as i32))).map_or(or, |v| v as i32 == a);
            // A video that says nothing: HD has the colors of HD.
            let hd = said(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0, MFVideoTransferMatrix_BT601.0, rows >= 600);
            let full = said(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_0_255.0, MFNominalRange_16_235.0, false);
            Ok(Picture { stride: stride as usize, rows: rows as usize, colors: Colors { hd, full } })
        }
    })
}

/// How decoded sound lies in memory.
#[derive(Debug, Clone, Copy)]
pub struct Wave {
    pub rate: u32,
    pub channels: usize,
    /// 32-bit float; otherwise 16-bit integer.
    pub float: bool,
}

pub fn sound(config: &[u8], rate: u32, channels: u16) -> Result<Decoder<Wave>> {
    // SAFETY: values of a media type made here.
    let input = unsafe {
        let m = MFCreateMediaType()?;
        m.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        m.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        m.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        m.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels as u32)?;
        m.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        m.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        // The rest of HEAACWAVEINFO: raw AAC, profile not said (0xFE), then the config.
        let extra = [&[0, 0, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0], config].concat();
        m.SetBlob(&MF_MT_USER_DATA, &extra)?;
        m
    };
    Decoder::new(&CLSID_MSAACDecMFT, &input, &[MFAudioFormat_Float, MFAudioFormat_PCM], |m, kind| {
        // SAFETY: reading values of a media type.
        let (rate, channels) = unsafe { (m.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, m.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?) };
        if !(4_000..=192_000).contains(&rate) || !(1..=8).contains(&channels) {
            return Err(E_INVALIDARG.into());
        }
        Ok(Wave { rate, channels: channels as usize, float: *kind == MFAudioFormat_Float })
    })
}
