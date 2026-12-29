//! Plays the live model's voice: PCM16 24 kHz mono through waveOut. Owned by
//! the session's thread.

use std::collections::VecDeque;

use windows::Win32::Media::Audio::{
    CALLBACK_NULL, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, waveOutClose, waveOutOpen,
    waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite,
};
use windows::Win32::Media::MMSYSERR_NOERROR;

const RATE: u32 = 24_000;
const WHDR_DONE: u32 = 0x1;
const SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;

/// A buffer the driver may still read: both parts stay at fixed addresses.
struct Chunk {
    header: Box<WAVEHDR>,
    _pcm: Box<[u8]>,
}

pub struct Speaker {
    wave: HWAVEOUT,
    queued: VecDeque<Chunk>,
}

impl Speaker {
    pub fn open() -> Result<Speaker, String> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut wave = HWAVEOUT::default();
        // SAFETY: opens the default output for this thread's use.
        let code = unsafe { waveOutOpen(Some(&mut wave), WAVE_MAPPER, &format, None, None, CALLBACK_NULL) };
        if code != MMSYSERR_NOERROR {
            return Err(format!("no speaker to play the voice on ({code})"));
        }
        Ok(Speaker {
            wave,
            queued: VecDeque::new(),
        })
    }

    pub fn play(&mut self, pcm: &[u8]) {
        self.reap(false);
        let mut pcm: Box<[u8]> = pcm[..pcm.len() - pcm.len() % 2].into();
        if pcm.is_empty() {
            return;
        }
        let mut header = Box::new(WAVEHDR {
            lpData: windows::core::PSTR(pcm.as_mut_ptr()),
            dwBufferLength: pcm.len() as u32,
            ..Default::default()
        });
        // SAFETY: header and data are boxed and kept in `queued` until the
        // driver has marked them done (or was reset).
        unsafe {
            if waveOutPrepareHeader(self.wave, &mut *header, SIZE) != MMSYSERR_NOERROR {
                return;
            }
            if waveOutWrite(self.wave, &mut *header, SIZE) != MMSYSERR_NOERROR {
                let _ = waveOutUnprepareHeader(self.wave, &mut *header, SIZE);
                return;
            }
        }
        self.queued.push_back(Chunk { header, _pcm: pcm });
    }

    /// Drop the buffers that have played (all of them after a reset).
    fn reap(&mut self, all: bool) {
        while let Some(c) = self.queued.front_mut() {
            // SAFETY: the driver writes the flag from its own thread.
            let flags = unsafe { std::ptr::read_volatile(&raw const c.header.dwFlags) };
            if !all && flags & WHDR_DONE == 0 {
                break;
            }
            // SAFETY: our own prepared header, no longer in use.
            unsafe {
                let _ = waveOutUnprepareHeader(self.wave, &mut *c.header, SIZE);
            }
            self.queued.pop_front();
        }
    }

    pub fn playing(&mut self) -> bool {
        self.reap(false);
        !self.queued.is_empty()
    }

    pub fn hush(&mut self) {
        // SAFETY: returns every queued buffer, marked done.
        unsafe {
            let _ = waveOutReset(self.wave);
        }
        self.reap(true);
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.hush();
        // SAFETY: our own device handle, nothing queued.
        unsafe {
            let _ = waveOutClose(self.wave);
        }
    }
}
