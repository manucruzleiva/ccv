//! Live volume / mute for the preview through its Windows audio session
//! (the per-app slider in the volume mixer), found by ffplay's PID.

#[cfg(windows)]
mod imp {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;

    pub struct SessionVolume(ISimpleAudioVolume);

    impl SessionVolume {
        /// None until ffplay has opened its audio output.
        pub fn find(pid: u32) -> Option<SessionVolume> {
            unsafe {
                // Already initialized by the GUI toolkit on this thread is fine.
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
                let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None).ok()?;
                let sessions = mgr.GetSessionEnumerator().ok()?;
                for i in 0..sessions.GetCount().ok()? {
                    let Ok(ctl) = sessions.GetSession(i) else { continue };
                    let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                    if ctl2.GetProcessId().ok() == Some(pid) {
                        return ctl.cast::<ISimpleAudioVolume>().ok().map(SessionVolume);
                    }
                }
                None
            }
        }

        pub fn set(&self, volume_pct: i64, muted: bool) -> bool {
            let level = (volume_pct.clamp(0, 100) as f32) / 100.0;
            unsafe {
                self.0.SetMasterVolume(level, std::ptr::null()).is_ok()
                    && self.0.SetMute(muted, std::ptr::null()).is_ok()
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct SessionVolume;
    impl SessionVolume {
        pub fn find(_pid: u32) -> Option<SessionVolume> {
            None
        }
        pub fn set(&self, _volume_pct: i64, _muted: bool) -> bool {
            false
        }
    }
}

pub use imp::SessionVolume;
