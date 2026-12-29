//! Spoken replies: the voice of Windows (SAPI), on this computer. Off by
//! default. Lives on the UI thread; speaking never blocks it.

use windows::Win32::Media::Speech::{ISpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SpVoice};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::PCWSTR;

use super::wide;

#[derive(Default)]
pub struct Speech {
    /// Made on first use.
    voice: Option<ISpVoice>,
}

impl Speech {
    /// Say `text` after what is still being said.
    pub fn say(&mut self, text: &str) -> Result<(), String> {
        if self.voice.is_none() {
            // SAFETY: a COM object of our own on the UI thread's apartment.
            let v: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }
                .map_err(|e| format!("spoken replies: no voice in Windows ({e})"))?;
            self.voice = Some(v);
        }
        let Some(v) = &self.voice else { return Ok(()) };
        let text = wide(text);
        // Plain text: a reply never reaches SAPI's XML commands.
        // SAFETY: SAPI copies the text before Speak returns.
        unsafe { v.Speak(PCWSTR(text.as_ptr()), (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32, None) }
            .map_err(|e| format!("spoken replies: {e}"))
    }

    /// Stop talking now.
    pub fn hush(&self) {
        if let Some(v) = &self.voice {
            // SAFETY: an empty text with "purge" drops the queue.
            unsafe {
                let _ = v.Speak(PCWSTR::null(), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None);
            }
        }
    }
}
