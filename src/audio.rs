use anyhow::{anyhow, Context, Result};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use windows::core::implement;
use windows::Win32::Foundation::{E_POINTER, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, AUDIO_VOLUME_NOTIFICATION_DATA,
    DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMDevice, IMMDeviceCollection,
    IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::System::Com::{
    CLSCTX, CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows_core::{
    GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR,
    Result as WinResult,
};

use crate::model::{AudioSignal, DeviceFlow, DeviceInfo, DeviceSnapshot};

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

const CLSID_POLICY_CONFIG_CLIENT: GUID =
    GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID =
    GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[repr(transparent)]
#[derive(Clone, PartialEq, Eq)]
struct IPolicyConfig(IUnknown);

unsafe impl Interface for IPolicyConfig {
    type Vtable = IPolicyConfig_Vtbl;
    const IID: GUID = IID_IPOLICY_CONFIG;
}

#[allow(non_snake_case)]
#[repr(C)]
struct IPolicyConfig_Vtbl {
    pub base__: IUnknown_Vtbl,
    pub GetMixFormat: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut *mut c_void) -> HRESULT,
    pub GetDeviceFormat:
        unsafe extern "system" fn(*mut c_void, PCWSTR, i32, *mut *mut c_void) -> HRESULT,
    pub ResetDeviceFormat: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    pub SetDeviceFormat:
        unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void, *mut c_void) -> HRESULT,
    pub GetProcessingPeriod:
        unsafe extern "system" fn(*mut c_void, PCWSTR, i32, *mut i64, *mut i64) -> HRESULT,
    pub SetProcessingPeriod: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut i64) -> HRESULT,
    pub GetShareMode: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    pub SetShareMode: unsafe extern "system" fn(*mut c_void, PCWSTR, *mut c_void) -> HRESULT,
    pub GetPropertyValue:
        unsafe extern "system" fn(*mut c_void, PCWSTR, *const c_void, *mut c_void) -> HRESULT,
    pub SetPropertyValue:
        unsafe extern "system" fn(*mut c_void, PCWSTR, *const c_void, *mut c_void) -> HRESULT,
    pub SetDefaultEndpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    pub SetEndpointVisibility: unsafe extern "system" fn(*mut c_void, PCWSTR, i32) -> HRESULT,
}

impl IPolicyConfig {
    unsafe fn set_default_endpoint(
        &self,
        device_id: &HSTRING,
        role: ERole,
    ) -> windows_core::Result<()> {
        let hr = (Interface::vtable(self).SetDefaultEndpoint)(
            Interface::as_raw(self),
            PCWSTR(device_id.as_ptr()),
            role,
        );
        hr.ok()
    }
}

#[allow(non_snake_case)]
#[repr(C)]
struct IMMDeviceManualVTable {
    pub base__: IUnknown_Vtbl,
    pub Activate:
        unsafe extern "system" fn(*mut c_void, *const GUID, CLSCTX, *const c_void, *mut *mut c_void)
            -> HRESULT,
    pub OpenPropertyStore: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
    pub GetId: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    pub GetState: unsafe extern "system" fn(*mut c_void, *mut DEVICE_STATE) -> HRESULT,
}

#[derive(Clone)]
pub struct AudioManager {
    inner: Arc<Mutex<AudioManagerInner>>,
}

struct AudioManagerInner {
    enumerator: IMMDeviceEnumerator,
    device_cache: Vec<DeviceSnapshot>,
    endpoint_monitors: HashMap<String, EndpointMonitor>,
    _notifier: IMMNotificationClient,
    tx: mpsc::UnboundedSender<AudioSignal>,
}

struct EndpointMonitor {
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl AudioManager {
    pub fn new(tx: mpsc::UnboundedSender<AudioSignal>) -> Result<Self> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .context("failed to create MMDeviceEnumerator")?;

        let notifier_impl = DeviceNotificationCallback { tx: tx.clone() };
        let notifier: IMMNotificationClient = notifier_impl.into();

        unsafe {
            enumerator
                .RegisterEndpointNotificationCallback(&notifier)
                .context("failed to register IMMNotificationClient")?;
        }

        let manager = Self {
            inner: Arc::new(Mutex::new(AudioManagerInner {
                enumerator,
                device_cache: Vec::new(),
                endpoint_monitors: HashMap::new(),
                _notifier: notifier,
                tx,
            })),
        };

        manager.refresh_device_cache()?;
        Ok(manager)
    }

    pub fn default_device_id(&self, flow: DeviceFlow) -> Result<String> {
        let enumerator = {
            let inner = self.inner.lock().unwrap();
            inner.enumerator.clone()
        };

        let (df, role) = match flow {
            DeviceFlow::Render => (eRender, eMultimedia),
            DeviceFlow::Capture => (eCapture, eCommunications),
        };

        let device = unsafe { enumerator.GetDefaultAudioEndpoint(df, role) }
            .context("GetDefaultAudioEndpoint failed")?;

        get_device_id(&device)
    }

    pub fn list_devices(&self) -> Result<Vec<DeviceInfo>> {
        let inner = self.inner.lock().unwrap();
        Ok(inner
            .device_cache
            .iter()
            .map(|d| DeviceInfo {
                id: d.id.clone(),
                name: d.name.clone(),
                is_default: d.is_default,
                flow: d.flow.clone(),
            })
            .collect())
    }

    pub fn refresh_device_cache(&self) -> Result<()> {
        let enumerator = {
            let inner = self.inner.lock().unwrap();
            inner.enumerator.clone()
        };

        let default_render_id = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) }
            .ok()
            .and_then(|dev| get_device_id(&dev).ok());

        let default_capture_id =
            unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications) }
                .ok()
                .and_then(|dev| get_device_id(&dev).ok());

        let mut devices = Vec::new();
        enumerate_flow_devices(
            &enumerator,
            eRender,
            DeviceFlow::Render,
            default_render_id.as_deref(),
            &mut devices,
        )?;
        enumerate_flow_devices(
            &enumerator,
            eCapture,
            DeviceFlow::Capture,
            default_capture_id.as_deref(),
            &mut devices,
        )?;

        let mut inner = self.inner.lock().unwrap();
        inner.device_cache = devices;
        Ok(())
    }

    pub fn update_cached_state(&self, device_id: &str, percent: u8, muted: bool) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(entry) = inner.device_cache.iter_mut().find(|d| d.id == device_id) {
            entry.percent = percent;
            entry.muted = muted;
        }
    }

    pub fn ensure_endpoint_monitor(&self, device_id: &str) -> Result<()> {
        let (enumerator, tx, already_present) = {
            let inner = self.inner.lock().unwrap();
            (
                inner.enumerator.clone(),
                inner.tx.clone(),
                inner.endpoint_monitors.contains_key(device_id),
            )
        };

        if already_present {
            return Ok(());
        }

        let dev = unsafe { enumerator.GetDevice(&HSTRING::from(device_id)) }
            .with_context(|| format!("GetDevice failed for '{device_id}'"))?;
        let endpoint = unsafe { activate_endpoint_volume(&dev)? };

        let callback_impl = EndpointVolumeCallback {
            device_id: device_id.to_string(),
            tx,
        };
        let callback: IAudioEndpointVolumeCallback = callback_impl.into();

        unsafe {
            endpoint
                .RegisterControlChangeNotify(&callback)
                .context("RegisterControlChangeNotify failed")?;
        }

        let mut inner = self.inner.lock().unwrap();
        inner.endpoint_monitors.insert(
            device_id.to_string(),
            EndpointMonitor { endpoint, callback },
        );

        Ok(())
    }

    pub fn retain_monitors(&self, required: &HashSet<String>) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        let existing: Vec<String> = inner.endpoint_monitors.keys().cloned().collect();

        for device_id in existing {
            if !required.contains(&device_id) {
                if let Some(monitor) = inner.endpoint_monitors.remove(&device_id) {
                    unsafe {
                        let _ = monitor.endpoint.UnregisterControlChangeNotify(&monitor.callback);
                    }
                }
            }
        }

        Ok(())
    }

    pub fn snapshot_for(&self, device_id: &str) -> Result<DeviceSnapshot> {
        let inner = self.inner.lock().unwrap();
        inner
            .device_cache
            .iter()
            .find(|d| d.id == device_id)
            .cloned()
            .ok_or_else(|| anyhow!("device not found in cache: {device_id}"))
    }

    pub fn toggle_mute(&self, device_id: &str) -> Result<()> {
        let enumerator = {
            let inner = self.inner.lock().unwrap();
            inner.enumerator.clone()
        };

        let dev = unsafe { enumerator.GetDevice(&HSTRING::from(device_id)) }
            .with_context(|| format!("GetDevice failed for '{device_id}'"))?;
        let endpoint = unsafe { activate_endpoint_volume(&dev)? };

        let muted = unsafe { endpoint.GetMute() }.context("GetMute failed")?;
        unsafe { endpoint.SetMute(!muted.as_bool(), std::ptr::null()) }.context("SetMute failed")?;
        Ok(())
    }

    pub fn adjust_volume_percent(&self, device_id: &str, delta_percent: i32) -> Result<()> {
        if delta_percent == 0 {
            return Ok(());
        }

        let enumerator = {
            let inner = self.inner.lock().unwrap();
            inner.enumerator.clone()
        };

        let dev = unsafe { enumerator.GetDevice(&HSTRING::from(device_id)) }
            .with_context(|| format!("GetDevice failed for '{device_id}'"))?;
        let endpoint = unsafe { activate_endpoint_volume(&dev)? };

        let current = unsafe { endpoint.GetMasterVolumeLevelScalar() }
            .context("GetMasterVolumeLevelScalar failed")?;

        let new_scalar = (current + (delta_percent as f32 / 100.0)).clamp(0.0, 1.0);

        unsafe {
            endpoint
                .SetMasterVolumeLevelScalar(new_scalar, std::ptr::null())
                .context("SetMasterVolumeLevelScalar failed")?;
        }

        let muted = unsafe { endpoint.GetMute() }.context("GetMute failed")?;
        let percent = (new_scalar * 100.0).round().clamp(0.0, 100.0) as u8;
        self.update_cached_state(device_id, percent, muted.as_bool());

        Ok(())
    }

    pub fn set_default_render_device(&self, device_id: &str) -> Result<()> {
        let device_id_h = HSTRING::from(device_id);

        let policy: IPolicyConfig =
            unsafe { CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) }
                .context("failed to create PolicyConfigClient")?;

        unsafe {
            policy
                .set_default_endpoint(&device_id_h, eConsole)
                .context("SetDefaultEndpoint(eConsole) failed")?;
            policy
                .set_default_endpoint(&device_id_h, eMultimedia)
                .context("SetDefaultEndpoint(eMultimedia) failed")?;
            policy
                .set_default_endpoint(&device_id_h, eCommunications)
                .context("SetDefaultEndpoint(eCommunications) failed")?;
        }

        Ok(())
    }
}

impl Drop for AudioManagerInner {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self._notifier);
        }

        for (_, monitor) in self.endpoint_monitors.drain() {
            unsafe {
                let _ = monitor
                    .endpoint
                    .UnregisterControlChangeNotify(&monitor.callback);
            }
        }
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct EndpointVolumeCallback {
    device_id: String,
    tx: mpsc::UnboundedSender<AudioSignal>,
}

impl IAudioEndpointVolumeCallback_Impl for EndpointVolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> WinResult<()> {
        if pnotify.is_null() {
            return Err(E_POINTER.into());
        }

        let data = unsafe { &*pnotify };
        let percent = (data.fMasterVolume * 100.0).round().clamp(0.0, 100.0) as u8;
        let muted = data.bMuted.as_bool();

        let _ = self.tx.send(AudioSignal::EndpointChanged {
            device_id: self.device_id.clone(),
            percent,
            muted,
        });

        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceNotificationCallback {
    tx: mpsc::UnboundedSender<AudioSignal>,
}

impl IMMNotificationClient_Impl for DeviceNotificationCallback_Impl {
    fn OnDeviceStateChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _dwnewstate: DEVICE_STATE,
    ) -> WinResult<()> {
        let _ = self.tx.send(AudioSignal::DeviceTopologyChanged);
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> WinResult<()> {
        let _ = self.tx.send(AudioSignal::DeviceTopologyChanged);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> WinResult<()> {
        let _ = self.tx.send(AudioSignal::DeviceTopologyChanged);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        _role: ERole,
        _pwstrdefaultdeviceid: &PCWSTR,
    ) -> WinResult<()> {
        if flow == eRender || flow == eCapture {
            let _ = self.tx.send(AudioSignal::DefaultChanged);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> WinResult<()> {
        let _ = self.tx.send(AudioSignal::DeviceTopologyChanged);
        Ok(())
    }
}

fn enumerate_flow_devices(
    enumerator: &IMMDeviceEnumerator,
    data_flow: EDataFlow,
    flow: DeviceFlow,
    default_id: Option<&str>,
    target: &mut Vec<DeviceSnapshot>,
) -> Result<()> {
    let collection: IMMDeviceCollection =
        unsafe { enumerator.EnumAudioEndpoints(data_flow, DEVICE_STATE_ACTIVE) }
            .context("EnumAudioEndpoints failed")?;

    let count = unsafe { collection.GetCount() }.context("GetCount failed")?;

    for i in 0..count {
        let dev = unsafe { collection.Item(i) }.context("Collection::Item failed")?;
        let id = get_device_id(&dev)?;
        let name = get_device_name(&dev).unwrap_or_else(|_| id.clone());

        let endpoint = unsafe { activate_endpoint_volume(&dev)? };
        let percent = unsafe { endpoint.GetMasterVolumeLevelScalar() }
            .context("GetMasterVolumeLevelScalar failed")?;
        let muted = unsafe { endpoint.GetMute() }.context("GetMute failed")?;

        target.push(DeviceSnapshot {
            id: id.clone(),
            name,
            percent: (percent * 100.0).round().clamp(0.0, 100.0) as u8,
            muted: muted.as_bool(),
            is_default: default_id.map(|d| d == id).unwrap_or(false),
            flow: flow.clone(),
        });
    }

    Ok(())
}

unsafe fn activate_endpoint_volume(dev: &IMMDevice) -> Result<IAudioEndpointVolume> {
    let vtbl = *(Interface::as_raw(dev) as *mut *mut IMMDeviceManualVTable);
    let mut obj: *mut c_void = std::ptr::null_mut();

    ((*vtbl).Activate)(
        Interface::as_raw(dev),
        &IAudioEndpointVolume::IID,
        CLSCTX_ALL,
        std::ptr::null(),
        &mut obj,
    )
    .ok()
    .context("IMMDevice::Activate<IAudioEndpointVolume> failed")?;

    Ok(IAudioEndpointVolume::from_raw(obj as _))
}

fn get_device_id(dev: &IMMDevice) -> Result<String> {
    let id = unsafe { dev.GetId() }.context("IMMDevice::GetId failed")?;

    let result = unsafe { id.to_string() }
        .map_err(|e| anyhow!("failed to convert device id to string: {e}"))?;

    if result.trim().is_empty() {
        unsafe {
            CoTaskMemFree(Some(id.0 as _));
        }
        return Err(anyhow!("device id is empty"));
    }

    unsafe {
        CoTaskMemFree(Some(id.0 as _));
    }

    Ok(result)
}

fn get_device_name(dev: &IMMDevice) -> Result<String> {
    let store: IPropertyStore =
        unsafe { dev.OpenPropertyStore(STGM_READ) }.context("OpenPropertyStore failed")?;

    let mut value: PROPVARIANT =
        unsafe { store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) }
            .context("GetValue(PKEY_Device_FriendlyName) failed")?;

    let result = unsafe {
        let pwstr = value.Anonymous.Anonymous.Anonymous.pwszVal;
        if pwstr.is_null() {
            Err(anyhow!("friendly name missing"))
        } else {
            PWSTR(pwstr.0)
                .to_string()
                .map_err(|e| anyhow!("failed to convert friendly name to string: {e}"))
        }
    };

    unsafe {
        let _ = PropVariantClear(&mut value);
    }

    result
}