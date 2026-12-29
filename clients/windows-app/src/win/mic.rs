//! Push to talk recording: the default microphone through waveIn, asked for
//! PCM16 at 24 kHz mono (what the brain takes; Windows converts). Recording
//! runs on its own thread until `stop`, which returns what was heard; Live
//! takes it as it comes with `drain`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Media::Audio::{
    CALLBACK_NULL, HWAVEIN, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, waveInAddBuffer, waveInClose,
    waveInOpen, waveInPrepareHeader, waveInReset, waveInStart, waveInStop, waveInUnprepareHeader,
};
use windows::Win32::Media::MMSYSERR_NOERROR;

const RATE: u32 = 24_000;
/// 100 ms per buffer.
const BUFFER_BYTES: usize = (RATE as usize) * 2 / 10;
const BUFFERS: usize = 8;
/// The brain transcribes at most 60 s; stop collecting a little after.
pub const MAX_BYTES: usize = (RATE as usize) * 2 * 62;
const WHDR_DONE: u32 = 0x1;

pub struct Recording {
    stop: Arc<AtomicBool>,
    heard: Arc<Mutex<Vec<u8>>>,
    thread: Option<JoinHandle<Result<(), String>>>,
}

fn take_all(heard: &Mutex<Vec<u8>>) -> Vec<u8> {
    std::mem::take(&mut *heard.lock().unwrap_or_else(|e| e.into_inner()))
}

impl Recording {
    /// Open the microphone and start recording. Fails at once when there is
    /// no microphone or Windows denies access (Settings > Privacy > Microphone).
    pub fn start() -> Result<Recording, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let flag = stop.clone();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        let thread = std::thread::Builder::new()
            .name("freefall-mic".into())
            .spawn(move || record(flag, into, ready_tx))
            .map_err(|e| format!("microphone: {e}"))?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Recording {
                stop,
                heard,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                Err("the microphone did not start".into())
            }
        }
    }

    /// Stop and return PCM16 little endian, 24 kHz mono.
    pub fn stop(mut self) -> Result<Vec<u8>, String> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.join().map_err(|_| "the microphone thread failed".to_string())??;
        }
        Ok(take_all(&self.heard))
    }

    /// What was heard since the last call.
    pub fn drain(&self) -> Vec<u8> {
        take_all(&self.heard)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        // However the recording ends, the microphone goes off.
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn mm(what: &str, code: u32) -> Result<(), String> {
    if code == MMSYSERR_NOERROR {
        Ok(())
    } else {
        Err(format!(
            "microphone: {what} failed ({code}). Check that a microphone is connected and that \
             Settings > Privacy & security > Microphone lets desktop apps use it."
        ))
    }
}

fn record(
    stop: Arc<AtomicBool>,
    heard: Arc<Mutex<Vec<u8>>>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut wave = HWAVEIN::default();
    // SAFETY: all waveIn calls happen on this thread; the headers and their
    // buffers stay at fixed addresses (boxed) until unprepared below.
    unsafe {
        if let Err(e) = mm(
            "open",
            waveInOpen(Some(&mut wave), WAVE_MAPPER, &format, None, None, CALLBACK_NULL),
        ) {
            let _ = ready.send(Err(e.clone()));
            return Err(e);
        }
        let mut buffers: Vec<Box<[u8]>> = (0..BUFFERS)
            .map(|_| vec![0u8; BUFFER_BYTES].into_boxed_slice())
            .collect();
        let mut headers: Box<[WAVEHDR]> = (0..BUFFERS).map(|_| WAVEHDR::default()).collect();
        let size = std::mem::size_of::<WAVEHDR>() as u32;
        let mut setup = Ok(());
        for (h, b) in headers.iter_mut().zip(buffers.iter_mut()) {
            h.lpData = windows::core::PSTR(b.as_mut_ptr());
            h.dwBufferLength = BUFFER_BYTES as u32;
            setup = setup
                .and_then(|_| mm("prepare", waveInPrepareHeader(wave, h, size)))
                .and_then(|_| mm("queue", waveInAddBuffer(wave, h, size)));
        }
        let setup = setup.and_then(|_| mm("start", waveInStart(wave)));
        let _ = ready.send(setup.clone());
        let take = |h: &WAVEHDR| take(h, &mut heard.lock().unwrap_or_else(|e| e.into_inner()));
        if setup.is_ok() {
            while !stop.load(Ordering::SeqCst) {
                for h in headers.iter_mut() {
                    if h.dwFlags & WHDR_DONE != 0 {
                        take(h);
                        h.dwFlags &= !WHDR_DONE;
                        let _ = waveInAddBuffer(wave, h, size);
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = waveInStop(wave);
        }
        // Reset returns every queued buffer, marked done, with what it holds.
        let _ = waveInReset(wave);
        for h in headers.iter_mut() {
            if h.dwFlags & WHDR_DONE != 0 {
                take(h);
            }
            let _ = waveInUnprepareHeader(wave, h, size);
        }
        let _ = waveInClose(wave);
        drop(buffers);
        setup
    }
}

/// Copy a finished buffer's bytes, up to the cap.
unsafe fn take(h: &WAVEHDR, pcm: &mut Vec<u8>) {
    let n = (h.dwBytesRecorded as usize).min(MAX_BYTES.saturating_sub(pcm.len()));
    let n = n - n % 2;
    if n > 0 {
        // SAFETY: lpData points at this header's buffer, dwBytesRecorded long.
        pcm.extend_from_slice(unsafe { std::slice::from_raw_parts(h.lpData.0, n) });
    }
}
