#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use std::sync::Mutex;

#[cfg(windows)]
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
#[cfg(windows)]
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
#[cfg(windows)]
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MuteOutcome {
    Muted,
    AlreadyMuted,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Requested,
    Failed,
}

#[cfg(any(windows, target_os = "macos", test))]
fn confirm_output(
    outcome: MuteOutcome,
    confirm: impl FnOnce() -> Result<bool, String>,
) -> Result<MuteOutcome, String> {
    if confirm()? {
        Ok(outcome)
    } else {
        Err("Current default output is not confirmed muted".into())
    }
}

#[cfg(windows)]
static MUTED_ENDPOINT: Mutex<WindowsMuteState> = Mutex::new(WindowsMuteState::new());

#[cfg(any(windows, test))]
const MAX_PENDING_WINDOWS_RESTORES: usize = 8;

#[cfg(any(windows, test))]
#[derive(Default)]
struct WindowsMuteState {
    active_endpoint: Option<String>,
    pending_restores: Vec<String>,
}

#[cfg(any(windows, test))]
impl WindowsMuteState {
    const fn new() -> Self {
        Self {
            active_endpoint: None,
            pending_restores: Vec::new(),
        }
    }

    fn begin(
        &mut self,
        snapshot_and_mute: impl FnOnce() -> Result<Option<String>, String>,
        confirm_current_mute: impl FnOnce() -> Result<bool, String>,
        mut restore: impl FnMut(&str) -> Result<(), String>,
    ) -> (MuteOutcome, Vec<String>) {
        if self.active_endpoint.is_some() {
            return match confirm_current_mute() {
                Ok(true) => (MuteOutcome::AlreadyMuted, Vec::new()),
                Ok(false) => (
                    MuteOutcome::Failed,
                    vec!["Current Windows output is no longer muted".into()],
                ),
                Err(err) => (MuteOutcome::Failed, vec![err]),
            };
        }

        let mut failures = self.retry_pending(&mut restore);
        let mut outcome = match snapshot_and_mute() {
            Ok(Some(endpoint)) => {
                self.active_endpoint = Some(endpoint);
                MuteOutcome::Muted
            }
            Ok(None) => MuteOutcome::AlreadyMuted,
            Err(err) => {
                failures.push(err);
                MuteOutcome::Failed
            }
        };
        if outcome != MuteOutcome::Failed {
            match confirm_output(outcome, confirm_current_mute) {
                Ok(confirmed) => outcome = confirmed,
                Err(err) => {
                    failures.push(err);
                    outcome = MuteOutcome::Failed;
                }
            }
        }
        (outcome, failures)
    }

    fn end(&mut self, mut restore: impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
        let mut failures = self.retry_pending(&mut restore);
        if let Some(endpoint) = self.active_endpoint.take() {
            if let Err(err) = restore(&endpoint) {
                self.defer_restore(endpoint);
                failures.push(err);
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    }

    fn retry_pending(
        &mut self,
        restore: &mut impl FnMut(&str) -> Result<(), String>,
    ) -> Vec<String> {
        let pending = std::mem::take(&mut self.pending_restores);
        let mut failures = Vec::new();
        for endpoint in pending {
            if let Err(err) = restore(&endpoint) {
                self.defer_restore(endpoint);
                failures.push(err);
            }
        }
        failures
    }

    fn defer_restore(&mut self, endpoint: String) {
        if self.pending_restores.contains(&endpoint) {
            return;
        }
        if self.pending_restores.len() == MAX_PENDING_WINDOWS_RESTORES {
            self.pending_restores.remove(0);
            log::warn!("Dropping oldest deferred Windows audio restore after reaching the bounded retry limit");
        }
        self.pending_restores.push(endpoint);
    }
}

#[cfg(target_os = "macos")]
static RESTORE_STATE: Mutex<MacRestoreState> = Mutex::new(MacRestoreState::Idle);
#[cfg(target_os = "macos")]
static WARNED_UNSUPPORTED_AUDIO_CONTROL: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug)]
enum MacRestoreState {
    Idle,
    Muted {
        device_id: u32,
        was_muted: bool,
    },
    Volume {
        device_id: u32,
        previous_volume: f32,
    },
}

#[cfg(target_os = "macos")]
static HOG_STATE: Mutex<HogState> = Mutex::new(HogState::Idle);
#[cfg(target_os = "macos")]
static WARNED_HOG_UNAVAILABLE: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "macos")]
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);
#[cfg(target_os = "macos")]
static ACTIVE_SESSION_ID: AtomicU64 = AtomicU64::new(0);

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug)]
enum HogState {
    Idle,
    Hogged { device_id: u32, session_id: u64 },
}

#[cfg(windows)]
fn snapshot_and_mute_windows() -> Result<Option<String>, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;
        let volume: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())?;
        if volume.GetMute().map_err(|e| e.to_string())?.as_bool() {
            return Ok(None);
        }
        let endpoint = windows_endpoint_id(&device)?;
        volume
            .SetMute(true, std::ptr::null())
            .map_err(|e| e.to_string())?;
        Ok(Some(endpoint))
    }
}

#[cfg(windows)]
fn windows_endpoint_id(device: &windows::Win32::Media::Audio::IMMDevice) -> Result<String, String> {
    unsafe {
        let id = device.GetId().map_err(|e| e.to_string())?;
        let endpoint = id.to_string().map_err(|e| e.to_string());
        windows::Win32::System::Com::CoTaskMemFree(Some(id.0.cast()));
        endpoint
    }
}

#[cfg(windows)]
fn open_windows_endpoint(endpoint: &str) -> Result<IAudioEndpointVolume, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let id = windows::core::HSTRING::from(endpoint);
        let device = enumerator.GetDevice(&id).map_err(|e| e.to_string())?;
        device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
fn restore_windows_endpoint(endpoint: &str) -> Result<(), String> {
    let volume = open_windows_endpoint(endpoint)?;
    unsafe { volume.SetMute(false, std::ptr::null()) }.map_err(|e| e.to_string())
}

/// Between 0 and 1, whether or not it is muted.
#[cfg(windows)]
fn windows_endpoint_volume(endpoint: &str) -> Result<f32, String> {
    let volume = open_windows_endpoint(endpoint)?;
    unsafe { volume.GetMasterVolumeLevelScalar() }.map_err(|e| e.to_string())
}

#[cfg(windows)]
fn confirm_current_windows_mute() -> Result<bool, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;
        let endpoint = windows_endpoint_id(&device)?;
        let volume: IAudioEndpointVolume = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| e.to_string())?;
        let muted = volume.GetMute().map_err(|e| e.to_string())?.as_bool();
        let current = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|e| e.to_string())?;
        Ok(muted && windows_endpoint_id(&current)? == endpoint)
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use coreaudio::sys::{
        kAudioDevicePropertyHogMode, kAudioDevicePropertyMute, kAudioDevicePropertyStreamFormat,
        kAudioDevicePropertyVolumeScalar, kAudioFormatFlagIsFloat, kAudioFormatFlagIsPacked,
        kAudioFormatLinearPCM, kAudioHardwareNoError, kAudioHardwarePropertyDefaultInputDevice,
        kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyElementMaster,
        kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput,
        kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject, AudioDeviceID,
        AudioObjectGetPropertyData, AudioObjectHasProperty,
        AudioObjectIsPropertySettable, AudioObjectPropertyAddress, AudioObjectSetPropertyData,
        AudioStreamBasicDescription, Boolean, OSStatus,
    };
    use std::mem;
    use std::ptr::null;

    use super::MacRestoreState;

    fn property_address(selector: u32, scope: u32) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: scope,
            mElement: kAudioObjectPropertyElementMaster,
        }
    }

    fn default_output_device() -> Result<AudioDeviceID, String> {
        let property_address = property_address(
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioObjectPropertyScopeGlobal,
        );
        let mut device_id: AudioDeviceID = 0;
        let mut data_size = mem::size_of::<AudioDeviceID>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                kAudioObjectSystemObject,
                &property_address as *const _,
                0,
                null(),
                &mut data_size,
                &mut device_id as *mut _ as *mut _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(device_id)
        } else {
            Err(format!(
                "Failed to get default output device for system audio control: OSStatus {status}"
            ))
        }
    }

    fn property_is_settable(
        device_id: AudioDeviceID,
        selector: u32,
        scope: u32,
    ) -> Result<bool, String> {
        let address = property_address(selector, scope);
        let has_property =
            unsafe { AudioObjectHasProperty(device_id, &address as *const _) } != 0 as Boolean;
        if !has_property {
            return Ok(false);
        }

        let mut settable: Boolean = 0;
        let status = unsafe {
            AudioObjectIsPropertySettable(device_id, &address as *const _, &mut settable)
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(settable != 0)
        } else {
            Err(format!(
                "Failed to inspect audio property settable state: selector={selector} status={status}"
            ))
        }
    }

    fn get_u32_property(
        device_id: AudioDeviceID,
        selector: u32,
        scope: u32,
    ) -> Result<u32, String> {
        let address = property_address(selector, scope);
        let mut value: u32 = 0;
        let mut data_size = mem::size_of::<u32>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &address as *const _,
                0,
                null(),
                &mut data_size,
                &mut value as *mut _ as *mut _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(value)
        } else {
            Err(format!(
                "Failed to read audio property: selector={selector} status={status}"
            ))
        }
    }

    fn get_f32_property(
        device_id: AudioDeviceID,
        selector: u32,
        scope: u32,
    ) -> Result<f32, String> {
        let address = property_address(selector, scope);
        let mut value: f32 = 0.0;
        let mut data_size = mem::size_of::<f32>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &address as *const _,
                0,
                null(),
                &mut data_size,
                &mut value as *mut _ as *mut _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(value)
        } else {
            Err(format!(
                "Failed to read audio property: selector={selector} status={status}"
            ))
        }
    }

    fn set_u32_property(
        device_id: AudioDeviceID,
        selector: u32,
        scope: u32,
        value: u32,
    ) -> Result<(), String> {
        let address = property_address(selector, scope);
        let data_size = mem::size_of::<u32>() as u32;
        let status = unsafe {
            AudioObjectSetPropertyData(
                device_id,
                &address as *const _,
                0,
                null(),
                data_size,
                &value as *const _ as *const _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(())
        } else {
            Err(format!(
                "Failed to set audio property: selector={selector} status={status}"
            ))
        }
    }

    fn set_f32_property(
        device_id: AudioDeviceID,
        selector: u32,
        scope: u32,
        value: f32,
    ) -> Result<(), String> {
        let address = property_address(selector, scope);
        let data_size = mem::size_of::<f32>() as u32;
        let status = unsafe {
            AudioObjectSetPropertyData(
                device_id,
                &address as *const _,
                0,
                null(),
                data_size,
                &value as *const _ as *const _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(())
        } else {
            Err(format!(
                "Failed to set audio property: selector={selector} status={status}"
            ))
        }
    }

    pub fn snapshot_and_mute() -> Result<Option<MacRestoreState>, String> {
        let device_id = default_output_device()?;

        if property_is_settable(
            device_id,
            kAudioDevicePropertyMute,
            kAudioObjectPropertyScopeOutput,
        )? {
            let was_muted = get_u32_property(
                device_id,
                kAudioDevicePropertyMute,
                kAudioObjectPropertyScopeOutput,
            )? != 0;
            set_u32_property(
                device_id,
                kAudioDevicePropertyMute,
                kAudioObjectPropertyScopeOutput,
                1,
            )?;
            return Ok(Some(MacRestoreState::Muted {
                device_id,
                was_muted,
            }));
        }

        if property_is_settable(
            device_id,
            kAudioDevicePropertyVolumeScalar,
            kAudioObjectPropertyScopeOutput,
        )? {
            let previous_volume = get_f32_property(
                device_id,
                kAudioDevicePropertyVolumeScalar,
                kAudioObjectPropertyScopeOutput,
            )?;
            set_f32_property(
                device_id,
                kAudioDevicePropertyVolumeScalar,
                kAudioObjectPropertyScopeOutput,
                0.0,
            )?;
            return Ok(Some(MacRestoreState::Volume {
                device_id,
                previous_volume,
            }));
        }

        Ok(None)
    }

    /// Whether something could be heard before this mute. Not every output says how loud it is.
    pub fn was_audible(before: MacRestoreState) -> bool {
        match before {
            MacRestoreState::Idle => false,
            MacRestoreState::Muted { was_muted: true, .. } => false,
            MacRestoreState::Muted { device_id, .. } => {
                get_f32_property(device_id, kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeOutput)
                    .map_or(true, |volume| volume > 0.0)
            }
            MacRestoreState::Volume { previous_volume, .. } => previous_volume > 0.0,
        }
    }

    pub fn restore(previous: MacRestoreState) -> Result<(), String> {
        match previous {
            MacRestoreState::Idle => Ok(()),
            MacRestoreState::Muted {
                device_id,
                was_muted,
            } => set_u32_property(
                device_id,
                kAudioDevicePropertyMute,
                kAudioObjectPropertyScopeOutput,
                if was_muted { 1 } else { 0 },
            ),
            MacRestoreState::Volume {
                device_id,
                previous_volume,
            } => set_f32_property(
                device_id,
                kAudioDevicePropertyVolumeScalar,
                kAudioObjectPropertyScopeOutput,
                previous_volume,
            ),
        }
    }

    pub fn confirm_current_mute() -> Result<bool, String> {
        let device_id = default_output_device()?;
        let muted = if property_is_settable(
            device_id,
            kAudioDevicePropertyMute,
            kAudioObjectPropertyScopeOutput,
        )? && get_u32_property(
            device_id,
            kAudioDevicePropertyMute,
            kAudioObjectPropertyScopeOutput,
        )? != 0
        {
            true
        } else if property_is_settable(
            device_id,
            kAudioDevicePropertyVolumeScalar,
            kAudioObjectPropertyScopeOutput,
        )? {
            get_f32_property(
                device_id,
                kAudioDevicePropertyVolumeScalar,
                kAudioObjectPropertyScopeOutput,
            )? == 0.0
        } else {
            false
        };
        Ok(muted && default_output_device()? == device_id)
    }

    pub(super) fn default_input_device() -> Result<AudioDeviceID, String> {
        let property_address = property_address(
            kAudioHardwarePropertyDefaultInputDevice,
            kAudioObjectPropertyScopeGlobal,
        );
        let mut device_id: AudioDeviceID = 0;
        let mut data_size = mem::size_of::<AudioDeviceID>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                kAudioObjectSystemObject,
                &property_address as *const _,
                0,
                null(),
                &mut data_size,
                &mut device_id as *mut _ as *mut _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(device_id)
        } else {
            Err(format!(
                "Failed to get default input device for exclusive mic access: OSStatus {status}"
            ))
        }
    }

    pub(super) fn default_input_format() -> Option<super::DefaultInputFormat> {
        let device_id = default_input_device().ok()?;
        let address =
            property_address(kAudioDevicePropertyStreamFormat, kAudioObjectPropertyScopeInput);
        let mut format: AudioStreamBasicDescription = unsafe { mem::zeroed() };
        let mut data_size = mem::size_of::<AudioStreamBasicDescription>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &address as *const _,
                0,
                null(),
                &mut data_size,
                &mut format as *mut _ as *mut _,
            )
        };
        let flags = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked;
        let floats = format.mFormatID == kAudioFormatLinearPCM
            && format.mFormatFlags & flags == flags
            && format.mBitsPerChannel == 32;
        let usable = format.mSampleRate >= 1.0 && format.mChannelsPerFrame > 0;
        (status == kAudioHardwareNoError as OSStatus && floats && usable)
            .then_some(super::DefaultInputFormat {
                device_id,
                sample_rate: format.mSampleRate as u32,
                channels: format.mChannelsPerFrame as u16,
            })
    }

    fn get_i32_property(
        device_id: AudioDeviceID,
        selector: u32,
        scope: u32,
    ) -> Result<i32, String> {
        let address = property_address(selector, scope);
        let mut value: i32 = 0;
        let mut data_size = mem::size_of::<i32>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &address as *const _,
                0,
                null(),
                &mut data_size,
                &mut value as *mut _ as *mut _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(value)
        } else {
            Err(format!(
                "Failed to read audio property: selector={selector} status={status}"
            ))
        }
    }

    fn set_i32_property(
        device_id: AudioDeviceID,
        selector: u32,
        scope: u32,
        value: i32,
    ) -> Result<(), String> {
        let address = property_address(selector, scope);
        let data_size = mem::size_of::<i32>() as u32;
        let status = unsafe {
            AudioObjectSetPropertyData(
                device_id,
                &address as *const _,
                0,
                null(),
                data_size,
                &value as *const _ as *const _,
            )
        };
        if status == kAudioHardwareNoError as OSStatus {
            Ok(())
        } else {
            Err(format!(
                "Failed to set audio property: selector={selector} status={status}"
            ))
        }
    }

    pub fn snapshot_and_hog() -> Result<Option<AudioDeviceID>, String> {
        let device_id = default_input_device()?;

        if !property_is_settable(
            device_id,
            kAudioDevicePropertyHogMode,
            kAudioObjectPropertyScopeGlobal,
        )? {
            return Ok(None);
        }

        let our_pid = std::process::id() as i32;
        set_i32_property(
            device_id,
            kAudioDevicePropertyHogMode,
            kAudioObjectPropertyScopeGlobal,
            our_pid,
        )?;

        let owner = get_i32_property(
            device_id,
            kAudioDevicePropertyHogMode,
            kAudioObjectPropertyScopeGlobal,
        )?;
        if owner == our_pid {
            Ok(Some(device_id))
        } else {
            Ok(None)
        }
    }

    pub fn release_hog(device_id: AudioDeviceID) -> Result<(), String> {
        set_i32_property(
            device_id,
            kAudioDevicePropertyHogMode,
            kAudioObjectPropertyScopeGlobal,
            -1,
        )
    }
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
)))]
fn set_system_muted(_muted: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::MuteOutcome;
    use std::process::{Command, Stdio};

    fn run(program: &str, args: &[&str]) -> Result<String, String> {
        let output = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| format!("{program} unavailable: {e}"))?;
        if !output.status.success() {
            return Err(format!("{program} {} failed", args.first().unwrap_or(&"")));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Sink {
        PipeWire(String),
        Pulse(String),
    }

    pub(super) fn parse_wpctl_id(inspect: &str) -> Option<String> {
        inspect.lines().find_map(|line| {
            let rest = line.trim().strip_prefix("id ")?;
            let id = rest.split(',').next()?.trim();
            (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then(|| id.to_string())
        })
    }

    pub fn default_sink() -> Result<(Sink, bool), String> {
        if let Ok(inspect) = run("wpctl", &["inspect", "@DEFAULT_AUDIO_SINK@"]) {
            if let Some(id) = parse_wpctl_id(&inspect) {
                if let Ok(volume) = run("wpctl", &["get-volume", &id]) {
                    return Ok((Sink::PipeWire(id), volume.contains("[MUTED]")));
                }
            }
        }
        let name = run("pactl", &["get-default-sink"])?.trim().to_string();
        if name.is_empty() {
            return Err("no default audio sink".into());
        }
        let mute = run("pactl", &["get-sink-mute", &name])?;
        Ok((Sink::Pulse(name), mute.contains("yes")))
    }

    pub fn current_default(sink: &Sink) -> Result<Sink, String> {
        if matches!(sink, Sink::PipeWire(_)) {
            let inspect = run("wpctl", &["inspect", "@DEFAULT_AUDIO_SINK@"])?;
            return parse_wpctl_id(&inspect)
                .map(Sink::PipeWire)
                .ok_or_else(|| "could not resolve the current PipeWire default".into());
        }
        let name = run("pactl", &["get-default-sink"])?.trim().to_string();
        if name.is_empty() {
            return Err("no default audio sink".into());
        }
        Ok(Sink::Pulse(name))
    }

    pub fn mute_current_output(
        muted_sinks: &mut Vec<Sink>,
        mut snapshot: impl FnMut() -> Result<(Sink, bool), String>,
        mut set_mute: impl FnMut(&Sink) -> Result<(), String>,
        mut read_mute: impl FnMut(&Sink) -> Result<bool, String>,
        mut current: impl FnMut(&Sink) -> Result<Sink, String>,
    ) -> Result<MuteOutcome, String> {
        for _ in 0..3 {
            let (sink, already_muted) = snapshot()?;
            if !already_muted {
                set_mute(&sink)?;
                if !muted_sinks.contains(&sink) {
                    muted_sinks.push(sink.clone());
                }
                if !read_mute(&sink)? {
                    return Err("System audio mute was not reflected by the audio server".into());
                }
            }
            if current(&sink)? == sink {
                return Ok(if already_muted {
                    MuteOutcome::AlreadyMuted
                } else {
                    MuteOutcome::Muted
                });
            }
        }
        Err("Default audio output kept changing during mute confirmation".into())
    }

    pub fn set_muted(sink: &Sink, muted: bool) -> Result<(), String> {
        let flag = if muted { "1" } else { "0" };
        match sink {
            Sink::PipeWire(id) => run("wpctl", &["set-mute", id, flag]).map(|_| ()),
            Sink::Pulse(name) => run("pactl", &["set-sink-mute", name, flag]).map(|_| ()),
        }
    }

    pub fn is_muted(sink: &Sink) -> Result<bool, String> {
        match sink {
            Sink::PipeWire(id) => Ok(run("wpctl", &["get-volume", id])?.contains("[MUTED]")),
            Sink::Pulse(name) => Ok(run("pactl", &["get-sink-mute", name])?.contains("yes")),
        }
    }

    /// Whether it would be heard without its mute.
    pub fn is_turned_up(sink: &Sink) -> bool {
        let volume = match sink {
            Sink::PipeWire(id) => run("wpctl", &["get-volume", id]),
            Sink::Pulse(name) => run("pactl", &["get-sink-volume", name]),
        };
        volume.is_ok_and(|volume| says_turned_up(&volume))
    }

    /// `Volume: 0.40 [MUTED]` from wpctl, or `Volume: front-left: 26214 /  40% / -23.88 dB, …`
    /// from pactl.
    pub(super) fn says_turned_up(volume: &str) -> bool {
        let wpctl = volume.trim().strip_prefix("Volume: ").and_then(|rest| rest.split_whitespace().next()?.parse::<f32>().ok());
        match wpctl {
            Some(level) => level > 0.0,
            None => volume.split_whitespace().any(|word| word.strip_suffix('%').and_then(|level| level.parse::<u32>().ok()).is_some_and(|level| level > 0)),
        }
    }

    pub fn restore_sink(
        sink: &Sink,
        set_mute: impl FnOnce(&Sink) -> Result<(), String>,
        read_mute: impl FnOnce(&Sink) -> Result<bool, String>,
    ) -> Result<(), String> {
        set_mute(sink)?;
        if read_mute(sink)? {
            Err("output remains muted after restore".into())
        } else {
            Ok(())
        }
    }

    pub fn restore_sinks(
        muted_sinks: &mut Vec<Sink>,
        mut restore: impl FnMut(&Sink) -> Result<(), String>,
    ) {
        muted_sinks.retain(|sink| {
            let mut last_error = String::new();
            for _ in 0..3 {
                match restore(sink) {
                    Ok(()) => {
                        log::info!("System audio output restored and confirmed unmuted");
                        return false;
                    }
                    Err(err) => last_error = err,
                }
            }
            log::warn!(
                "Failed to restore system audio; keeping output for a later retry: {last_error}"
            );
            true
        });
    }
}

#[cfg(target_os = "linux")]
static LINUX_MUTED_SINKS: Mutex<Vec<linux::Sink>> = Mutex::new(Vec::new());

#[cfg(windows)]
pub fn mute() -> MuteOutcome {
    let mut muted = match MUTED_ENDPOINT.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log::warn!("System mute state lock was poisoned; recovering");
            poisoned.into_inner()
        }
    };

    let (outcome, failures) = muted.begin(
        snapshot_and_mute_windows,
        confirm_current_windows_mute,
        restore_windows_endpoint,
    );
    for err in &failures {
        log::warn!("Failed to apply Windows audio mute state: {err}");
    }
    outcome
}

#[cfg(windows)]
pub fn unmute() {
    let mut muted = match MUTED_ENDPOINT.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log::warn!("System mute state lock was poisoned; recovering");
            poisoned.into_inner()
        }
    };

    if let Err(err) = muted.end(restore_windows_endpoint) {
        log::warn!("Failed to unmute system audio; restoration will be retried: {err}");
    }
}

#[cfg(target_os = "macos")]
#[derive(PartialEq, Eq)]
pub(crate) struct DefaultInputFormat {
    device_id: u32,
    pub(crate) sample_rate: u32,
    pub(crate) channels: u16,
}

/// How the default microphone gives its sound, if that is ordinary 32-bit floats.
#[cfg(target_os = "macos")]
pub(crate) fn default_input_format() -> Option<DefaultInputFormat> {
    macos::default_input_format()
}

#[cfg(target_os = "macos")]
pub fn mute() -> MuteOutcome {
    let mut restore_state = match RESTORE_STATE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log::warn!("System audio restore state lock was poisoned; recovering");
            poisoned.into_inner()
        }
    };

    if !matches!(*restore_state, MacRestoreState::Idle) {
        return match macos::confirm_current_mute() {
            Ok(true) => MuteOutcome::AlreadyMuted,
            Ok(false) => MuteOutcome::Failed,
            Err(err) => {
                log::warn!("Could not confirm current macOS output mute: {err}");
                MuteOutcome::Failed
            }
        };
    }

    match macos::snapshot_and_mute() {
        Ok(Some(snapshot)) => {
            *restore_state = snapshot;
            match confirm_output(MuteOutcome::Muted, macos::confirm_current_mute) {
                Ok(outcome) => outcome,
                Err(err) => {
                    log::warn!("Could not confirm initial macOS output mute: {err}");
                    MuteOutcome::Failed
                }
            }
        }
        Ok(None) => {
            if !WARNED_UNSUPPORTED_AUDIO_CONTROL.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "Default macOS output device does not expose a writable mute or master volume property; auto-mute is unavailable for this device"
                );
            }
            MuteOutcome::Failed
        }
        Err(err) => {
            log::warn!("Failed to mute system audio: {err}");
            MuteOutcome::Failed
        }
    }
}

#[cfg(target_os = "macos")]
pub fn unmute() {
    let mut restore_state = match RESTORE_STATE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log::warn!("System audio restore state lock was poisoned; recovering");
            poisoned.into_inner()
        }
    };

    let snapshot = *restore_state;
    if matches!(snapshot, MacRestoreState::Idle) {
        return;
    }

    *restore_state = MacRestoreState::Idle;

    if let Err(err) = macos::restore(snapshot) {
        log::warn!("Failed to restore system audio: {err}");
    }
}

#[cfg(target_os = "macos")]
pub fn register_session() -> u64 {
    let session_id = NEXT_SESSION_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_SESSION_ID.store(session_id, Ordering::SeqCst);
    session_id
}

#[cfg(target_os = "macos")]
pub fn hog_mic(session_id: u64) {
    if ACTIVE_SESSION_ID.load(Ordering::SeqCst) != session_id {
        return;
    }

    let state = match HOG_STATE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log::warn!("Exclusive mic state lock was poisoned; recovering");
            poisoned.into_inner()
        }
    };

    let mut state = state;
    if let HogState::Hogged { device_id, .. } = *state {
        match macos::default_input_device() {
            Ok(default_device) if default_device == device_id => {
                if ACTIVE_SESSION_ID.load(Ordering::SeqCst) == session_id {
                    *state = HogState::Hogged {
                        device_id,
                        session_id,
                    };
                }
                return;
            }
            _ => {
                let _ = macos::release_hog(device_id);
                *state = HogState::Idle;
            }
        }
    }

    let result = macos::snapshot_and_hog();

    if ACTIVE_SESSION_ID.load(Ordering::SeqCst) != session_id {
        if let Ok(Some(device_id)) = result {
            let _ = macos::release_hog(device_id);
        }
        return;
    }

    if !matches!(*state, HogState::Idle) {
        if let Ok(Some(device_id)) = result {
            let _ = macos::release_hog(device_id);
        }
        return;
    }

    match result {
        Ok(Some(device_id)) => {
            *state = HogState::Hogged {
                device_id,
                session_id,
            };
        }
        Ok(None) => {
            if !WARNED_HOG_UNAVAILABLE.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "Exclusive microphone access is unavailable for the default input device (not settable or already owned by another process)"
                );
            }
        }
        Err(err) => {
            log::warn!("Failed to acquire exclusive microphone access: {err}");
        }
    }
}

#[cfg(target_os = "macos")]
pub fn release_mic(session_id: u64) {
    let _ = ACTIVE_SESSION_ID.compare_exchange(session_id, 0, Ordering::SeqCst, Ordering::SeqCst);

    let mut state = match HOG_STATE.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log::warn!("Exclusive mic state lock was poisoned; recovering");
            poisoned.into_inner()
        }
    };

    let device_id = match *state {
        HogState::Idle => return,
        HogState::Hogged {
            device_id,
            session_id: owner_session_id,
        } if owner_session_id == session_id => device_id,
        HogState::Hogged { .. } => return,
    };

    *state = HogState::Idle;

    if let Err(err) = macos::release_hog(device_id) {
        log::warn!("Failed to release exclusive microphone access: {err}");
    }
}

#[cfg(target_os = "linux")]
pub fn mute() -> MuteOutcome {
    let mut muted_sinks = match LINUX_MUTED_SINKS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    match linux::mute_current_output(
        &mut muted_sinks,
        linux::default_sink,
        |sink| linux::set_muted(sink, true),
        linux::is_muted,
        linux::current_default,
    ) {
        Ok(outcome) => outcome,
        Err(err) => {
            log::warn!("Could not confirm system audio mute: {err}");
            MuteOutcome::Failed
        }
    }
}

#[cfg(target_os = "linux")]
pub fn unmute() {
    let mut muted_sinks = match LINUX_MUTED_SINKS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    linux::restore_sinks(&mut muted_sinks, |sink| {
        linux::restore_sink(sink, |sink| linux::set_muted(sink, false), linux::is_muted)
    });
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::linux::{mute_current_output, Sink};
    use super::MuteOutcome;
    use std::cell::{Cell, RefCell};

    #[test]
    fn an_output_that_is_turned_all_the_way_down_is_silent_already() {
        use super::linux::says_turned_up;
        assert!(says_turned_up("Volume: 0.40 [MUTED]\n"));
        assert!(!says_turned_up("Volume: 0.00 [MUTED]\n"));
        assert!(says_turned_up("Volume: front-left: 0 /   0% / -inf dB,   front-right: 26214 /  40% / -23.88 dB\n        balance 1.00\n"));
        assert!(!says_turned_up("Volume: front-left: 0 /   0% / -inf dB,   front-right: 0 /   0% / -inf dB\n        balance 0.00\n"));
    }

    #[test]
    fn failed_output_restore_is_retained_for_retry() {
        let sink = Sink::PipeWire("123".into());
        let mut pending = vec![sink.clone()];
        super::linux::restore_sinks(&mut pending, |_| Err("temporary failure".into()));
        assert_eq!(pending, vec![sink]);
        super::linux::restore_sinks(&mut pending, |_| Ok(()));
        assert!(pending.is_empty());
    }

    #[test]
    fn transient_output_restore_failure_is_retried_immediately() {
        let mut pending = vec![Sink::PipeWire("123".into())];
        let attempts = Cell::new(0);
        super::linux::restore_sinks(&mut pending, |_| {
            attempts.set(attempts.get() + 1);
            if attempts.get() == 1 {
                Err("temporary failure".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(attempts.get(), 2);
        assert!(pending.is_empty());
    }

    #[test]
    fn output_still_muted_after_successful_command_stays_pending() {
        let mut pending = vec![Sink::PipeWire("123".into())];
        let muted = Cell::new(true);
        super::linux::restore_sinks(&mut pending, |sink| {
            super::linux::restore_sink(sink, |_| Ok(()), |_| Ok(muted.get()))
        });
        assert_eq!(pending.len(), 1);
        muted.set(false);
        super::linux::restore_sinks(&mut pending, |sink| {
            super::linux::restore_sink(sink, |_| Ok(()), |_| Ok(muted.get()))
        });
        assert!(pending.is_empty());
    }

    #[test]
    fn default_switch_during_confirmation_mutes_the_new_output() {
        for sink in [Sink::PipeWire as fn(String) -> Sink, Sink::Pulse] {
            for initially_muted in [false, true] {
                let a = sink("A".into());
                let b = sink("B".into());
                let os_muted = RefCell::new(if initially_muted {
                    vec![a.clone()]
                } else {
                    vec![]
                });
                let snapshots = Cell::new(0);
                let mut owned = Vec::new();
                let outcome = mute_current_output(
                    &mut owned,
                    || {
                        let output = if snapshots.replace(snapshots.get() + 1) == 0 {
                            &a
                        } else {
                            &b
                        };
                        Ok((output.clone(), os_muted.borrow().contains(output)))
                    },
                    |output| {
                        os_muted.borrow_mut().push(output.clone());
                        Ok(())
                    },
                    |output| Ok(os_muted.borrow().contains(output)),
                    |_| Ok(b.clone()),
                )
                .unwrap();
                assert_eq!(outcome, MuteOutcome::Muted);
                assert_eq!(snapshots.get(), 2);
                assert!(os_muted.borrow().contains(&b));
                assert_eq!(owned, if initially_muted { vec![b] } else { vec![a, b] });
            }
        }
    }

    #[test]
    fn repeated_default_changes_are_bounded_and_keep_restore_ownership() {
        let attempts = Cell::new(0);
        let mut owned = Vec::new();
        let outcome = mute_current_output(
            &mut owned,
            || {
                let id = attempts.replace(attempts.get() + 1);
                Ok((Sink::PipeWire(id.to_string()), false))
            },
            |_| Ok(()),
            |_| Ok(true),
            |_| Ok(Sink::PipeWire("next".into())),
        );
        assert!(outcome.is_err());
        assert_eq!(attempts.get(), 3);
        assert_eq!(owned.len(), 3);
    }

    #[test]
    fn stable_already_muted_output_is_confirmed_without_taking_restore_ownership() {
        let sink = Sink::PipeWire("A".into());
        let mut owned = Vec::new();
        let outcome = mute_current_output(
            &mut owned,
            || Ok((sink.clone(), true)),
            |_| panic!("must not modify an already-muted output"),
            |_| panic!("snapshot already read mute state"),
            |_| Ok(sink.clone()),
        )
        .unwrap();
        assert_eq!(outcome, MuteOutcome::AlreadyMuted);
        assert!(owned.is_empty());
    }

    #[test]
    fn wpctl_inspect_header_yields_node_id() {
        assert_eq!(
            super::linux::parse_wpctl_id(
                "id 34, type PipeWire:Interface:Node\n  alsa.card = \"0\""
            ),
            Some("34".to_string())
        );
        assert_eq!(
            super::linux::parse_wpctl_id(
                "diagnostic banner\n  id 52, type PipeWire:Interface:Node"
            ),
            Some("52".to_string())
        );
        assert_eq!(super::linux::parse_wpctl_id("Object not found"), None);
    }

    fn wpctl_default_sink_muted() -> bool {
        let out = std::process::Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
            .expect("wpctl");
        String::from_utf8_lossy(&out.stdout).contains("[MUTED]")
    }

    #[test]
    #[ignore = "mutes the real default sink"]
    fn live_mute_latency() {
        if wpctl_default_sink_muted() {
            eprintln!("default sink already muted; skipping");
            return;
        }
        let mut samples = Vec::new();
        for _ in 0..8 {
            let start = std::time::Instant::now();
            let _ = super::mute();
            let elapsed = start.elapsed();
            let muted = wpctl_default_sink_muted();
            super::unmute();
            assert!(muted, "mute() returned but the sink is not muted");
            assert!(!wpctl_default_sink_muted(), "unmute() did not restore");
            samples.push(elapsed.as_secs_f64() * 1000.0);
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        eprintln!(
            "LIVE mute() latency ms: min={:.1} median={:.1} max={:.1} all={:?}",
            samples[0],
            samples[samples.len() / 2],
            samples[samples.len() - 1],
            samples
                .iter()
                .map(|s| format!("{s:.1}"))
                .collect::<Vec<_>>()
        );
    }
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
)))]
pub fn mute() -> MuteOutcome {
    match set_system_muted(true) {
        Ok(()) => MuteOutcome::Muted,
        Err(_) => MuteOutcome::Failed,
    }
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
)))]
pub fn unmute() {
    let _ = set_system_muted(false);
}

static ANDROID_MUTE_REQUESTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn android_mute_requested() -> bool {
    ANDROID_MUTE_REQUESTED.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(target_os = "android")]
pub fn mute() -> MuteOutcome {
    ANDROID_MUTE_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
    if update_android_media_mute(true) {
        MuteOutcome::Requested
    } else {
        MuteOutcome::Failed
    }
}

#[cfg(target_os = "android")]
pub fn unmute() {
    ANDROID_MUTE_REQUESTED.store(false, std::sync::atomic::Ordering::Relaxed);
    update_android_media_mute(false);
}

#[cfg(target_os = "android")]
fn update_android_media_mute(muted: bool) -> bool {
    tell_android_application("updateMediaMute", muted)
}

#[cfg(target_os = "android")]
pub(crate) fn update_android_media_pause(pause: bool) {
    tell_android_application("updateMediaPause", pause);
}

#[cfg(target_os = "android")]
fn tell_android_application(method: &str, value: bool) -> bool {
    use jni::objects::{JObject, JValue};

    let result = (|| -> jni::errors::Result<()> {
        let context = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast())? };
        let mut env = vm.attach_current_thread()?;
        let application = unsafe { JObject::from_raw(context.context().cast()) };
        let result = env.call_method(
            &application,
            method,
            "(Z)V",
            &[JValue::Bool(value.into())],
        );
        if env.exception_check()? {
            env.exception_clear()?;
        }
        result.map(|_| ())
    })();
    if let Err(error) = &result {
        log::warn!("Android {method} failed: {error}");
    }
    result.is_ok()
}

#[cfg(not(target_os = "macos"))]
pub fn register_session() -> u64 {
    0
}

#[cfg(not(target_os = "macos"))]
pub fn hog_mic(_session_id: u64) {}

#[cfg(not(target_os = "macos"))]
pub fn release_mic(_session_id: u64) {}

#[cfg(test)]
mod windows_mute_state_tests {
    use super::{MuteOutcome, WindowsMuteState};
    use std::cell::Cell;

    #[test]
    fn fresh_windows_mute_requires_current_output_confirmation_and_retains_restore() {
        for confirmation in [Ok(false), Err("output unavailable".into()), Ok(true)] {
            let mut state = WindowsMuteState::new();
            let confirmed = confirmation == Ok(true);
            let (outcome, _) = state.begin(
                || Ok(Some("original-output".into())),
                || confirmation,
                |_| Ok(()),
            );
            assert_eq!(
                outcome,
                if confirmed {
                    MuteOutcome::Muted
                } else {
                    MuteOutcome::Failed
                }
            );
            assert_eq!(state.active_endpoint.as_deref(), Some("original-output"));
            let mut restored = None;
            state
                .end(|endpoint| {
                    restored = Some(endpoint.to_string());
                    Ok(())
                })
                .unwrap();
            assert_eq!(restored.as_deref(), Some("original-output"));
        }
    }

    #[test]
    fn initial_and_already_muted_outcomes_require_current_output_confirmation() {
        for outcome in [MuteOutcome::Muted, MuteOutcome::AlreadyMuted] {
            assert_eq!(super::confirm_output(outcome, || Ok(true)), Ok(outcome));
            assert!(super::confirm_output(outcome, || Ok(false)).is_err());
            assert!(super::confirm_output(outcome, || Err("read failed".into())).is_err());
        }
    }

    #[test]
    fn failed_restore_does_not_block_a_later_default_endpoint_mute() {
        let mut state = WindowsMuteState::new();
        let mut restore_attempts = Vec::new();

        state.begin(
            || Ok(Some("removed-endpoint".to_string())),
            || Ok(true),
            |endpoint| {
                restore_attempts.push(endpoint.to_string());
                Ok(())
            },
        );
        assert_eq!(state.active_endpoint.as_deref(), Some("removed-endpoint"));

        let restore_result = state.end(|endpoint| {
            restore_attempts.push(endpoint.to_string());
            Err("endpoint disappeared".to_string())
        });
        assert!(restore_result.is_err());
        assert_eq!(state.active_endpoint, None);
        assert_eq!(state.pending_restores, ["removed-endpoint"]);

        let new_endpoint_muted = Cell::new(false);
        state.begin(
            || {
                new_endpoint_muted.set(true);
                Ok(Some("current-endpoint".to_string()))
            },
            || Ok(true),
            |endpoint| {
                restore_attempts.push(endpoint.to_string());
                if endpoint == "removed-endpoint" {
                    Err("endpoint is still unavailable".to_string())
                } else {
                    Ok(())
                }
            },
        );
        assert!(new_endpoint_muted.get());
        assert_eq!(state.active_endpoint.as_deref(), Some("current-endpoint"));
        assert_eq!(state.pending_restores, ["removed-endpoint"]);

        state
            .end(|endpoint| {
                restore_attempts.push(endpoint.to_string());
                Ok(())
            })
            .unwrap();
        assert_eq!(state.active_endpoint, None);

        state.begin(
            || Ok(None),
            || Ok(true),
            |endpoint| {
                restore_attempts.push(endpoint.to_string());
                Ok(())
            },
        );
        assert!(state.pending_restores.is_empty());
        assert_eq!(state.active_endpoint, None);
        assert!(
            restore_attempts
                .iter()
                .filter(|id| *id == "removed-endpoint")
                .count()
                >= 3
        );
    }

    #[test]
    fn deferred_windows_restores_are_deduplicated_and_bounded() {
        let mut state = WindowsMuteState::new();
        for index in 0..12 {
            state.defer_restore(format!("endpoint-{index}"));
        }
        state.defer_restore("endpoint-11".to_string());

        assert_eq!(
            state.pending_restores.len(),
            super::MAX_PENDING_WINDOWS_RESTORES
        );
        assert_eq!(
            state.pending_restores.last().map(String::as_str),
            Some("endpoint-11")
        );
        let mut sorted = state.pending_restores.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), state.pending_restores.len());
    }

    #[test]
    fn unmute_retries_pending_restore_without_an_active_endpoint() {
        let mut state = WindowsMuteState::new();
        state.begin(
            || Ok(Some("temporarily-missing".to_string())),
            || Ok(true),
            |_| Ok(()),
        );
        assert!(state
            .end(|_| Err("endpoint unavailable".to_string()))
            .is_err());
        assert_eq!(state.active_endpoint, None);
        assert_eq!(state.pending_restores, ["temporarily-missing"]);

        let mut restored = None;
        state
            .end(|endpoint| {
                restored = Some(endpoint.to_string());
                Ok(())
            })
            .unwrap();

        assert_eq!(restored.as_deref(), Some("temporarily-missing"));
        assert!(state.pending_restores.is_empty());
        assert_eq!(state.active_endpoint, None);
    }

    #[test]
    fn existing_windows_lease_requires_fresh_default_output_confirmation() {
        let mut state = WindowsMuteState::new();
        state.begin(
            || Ok(Some("original-output".into())),
            || Ok(true),
            |_| Ok(()),
        );

        for current in [Ok(false), Err("audio server unavailable".into()), Ok(true)] {
            let expected = if current == Ok(true) {
                MuteOutcome::AlreadyMuted
            } else {
                MuteOutcome::Failed
            };
            let (outcome, _) = state.begin(
                || panic!("must preserve restore snapshot"),
                || current,
                |_| panic!("must not restore during confirmation"),
            );
            assert_eq!(outcome, expected);
            assert_eq!(state.active_endpoint.as_deref(), Some("original-output"));
        }
        let mut restored = Vec::new();
        state
            .end(|endpoint| {
                restored.push(endpoint.to_owned());
                Ok(())
            })
            .unwrap();
        assert_eq!(restored, ["original-output"]);
    }
}

/// Whether something could be heard here if Verenu had not silenced this device. Not if it was
/// muted before, or turned all the way down.
pub(crate) fn is_holding() -> bool {
    #[cfg(windows)]
    {
        let endpoint = MUTED_ENDPOINT.lock().unwrap_or_else(|err| err.into_inner()).active_endpoint.clone();
        endpoint.is_some_and(|endpoint| windows_endpoint_volume(&endpoint).is_ok_and(|volume| volume > 0.0))
    }
    #[cfg(target_os = "macos")]
    {
        macos::was_audible(*RESTORE_STATE.lock().unwrap_or_else(|err| err.into_inner()))
    }
    #[cfg(target_os = "linux")]
    {
        LINUX_MUTED_SINKS.lock().unwrap_or_else(|err| err.into_inner()).iter().any(linux::is_turned_up)
    }
    // Android decides on its own what there is to mute.
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        android_mute_requested()
    }
}

/// Whether the current output is silent, or `None` if it does not say.
pub(crate) fn is_output_muted() -> Option<bool> {
    #[cfg(windows)]
    let muted = confirm_current_windows_mute();
    #[cfg(target_os = "macos")]
    let muted = macos::confirm_current_mute();
    #[cfg(target_os = "linux")]
    let muted = linux::default_sink().map(|(_, muted)| muted);
    // The service that shows the pill on Android looks at this itself.
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let muted = Err::<bool, String>("not asked here".into());
    muted.ok()
}
