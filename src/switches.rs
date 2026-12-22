//! Windows switches without a public API for desktop apps: airplane mode, night light and which screens are on.
//! What they look like inside was learnt from https://github.com/Rover1218/PixelPerch.
use crate::controls::Display;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_TOPOLOGY_ID, GetDisplayConfigBufferSizes,
    QDC_ALL_PATHS, QDC_DATABASE_CURRENT, QUERY_DISPLAY_CONFIG_FLAGS, QueryDisplayConfig, SDC_APPLY, SDC_TOPOLOGY_CLONE,
    SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL, SDC_TOPOLOGY_INTERNAL, SET_DISPLAY_CONFIG_FLAGS, SetDisplayConfig,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{GUID, HRESULT, IUnknown, PCWSTR, interface, w};

/// The object behind the Airplane mode button of Windows.
const RADIO_MANAGER: GUID = GUID::from_u128(0x581333f6_28db_41be_bc7a_ff201f12f3f6);

#[interface("db3afbfb-08e6-46c6-aa70-bf9a34c30ab7")]
unsafe trait IRadioManager: IUnknown {
    fn is_supported(&self, supported: *mut u32) -> HRESULT;
    fn get_instances(&self, instances: *mut *mut core::ffi::c_void) -> HRESULT;
    fn get_system_state(&self, enabled: *mut i32, policy: *mut i32, reason: *mut i32) -> HRESULT;
    fn set_system_state(&self, enabled: i32) -> HRESULT;
}

fn radio_manager() -> Option<IRadioManager> {
    // SAFETY: plain COM call; the interface is released on drop.
    unsafe { CoCreateInstance(&RADIO_MANAGER, None, CLSCTX_ALL).ok() }
}

pub fn airplane() -> Option<bool> {
    let (mut enabled, mut policy, mut reason) = (0, 0, 0);
    // SAFETY: the three outputs outlive the call.
    let said = unsafe { radio_manager()?.get_system_state(&mut enabled, &mut policy, &mut reason) };
    said.is_ok().then_some(enabled == 0)
}

pub fn set_airplane(on: bool) {
    if let Some(manager) = radio_manager() {
        // SAFETY: call on a live interface.
        let _ = unsafe { manager.set_system_state(i32::from(!on)) };
    }
}

const NIGHT_KEY: PCWSTR = w!(
    r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate"
);
const NIGHT_VALUE: PCWSTR = w!("Data");

/// Start of the stored state, then the time it was saved and `NIGHT_MIDDLE`.
const NIGHT_HEAD: [u8; 10] = [0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06];
const NIGHT_MIDDLE: [u8; 3] = [0x2A, 0x2B, 0x0E];
/// What is stored until night light is used for the first time.
const NIGHT_UNUSED: [u8; 13] = [
    0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x2A, 0x00, 0x00, 0x00,
];

/// Seven bits a byte, the low ones first; the top bit says there is more.
fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while n > 0x7F {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

/// On or off and when it was saved, in seconds. `None` for a format this code does not know, which is never written over.
fn parse_night(data: &[u8]) -> Option<(bool, u64)> {
    if data == NIGHT_UNUSED {
        return Some((false, 0));
    }
    let time = data.strip_prefix(&NIGHT_HEAD)?.get(..5)?;
    let state = data.get(15..)?.strip_prefix(&NIGHT_MIDDLE)?;
    let on = match state.first()? {
        0x15 => true,
        0x13 => false,
        _ => return None,
    };
    let saved = time.iter().rev().fold(0, |n, b| n << 7 | u64::from(b & 0x7F));
    Some((on, saved))
}

fn night_blob(on: bool, unix_secs: u64) -> Vec<u8> {
    // 100 ns ticks since 1601.
    let filetime = (unix_secs + 11_644_473_600) * 10_000_000;
    let (state, extra): (u8, &[u8]) = if on { (0x15, &[0x10, 0x00]) } else { (0x13, &[]) };
    [
        &NIGHT_HEAD[..],
        &varint(unix_secs),
        &NIGHT_MIDDLE,
        &[state, 0x43, 0x42, 0x01, 0x00],
        extra,
        &[0xD0, 0x0A, 0x02, 0xC6, 0x14],
        &varint(filetime),
        &[0; 4],
    ]
    .concat()
}

fn stored_night() -> Option<(bool, u64)> {
    let mut data = [0u8; 256];
    let mut len = data.len() as u32;
    // SAFETY: the buffer is as big as said and outlives the call.
    let said = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            NIGHT_KEY,
            NIGHT_VALUE,
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    parse_night(said.is_ok().then_some(&data[..len as usize])?)
}

pub fn night_light() -> Option<bool> {
    stored_night().map(|(on, _)| on)
}

pub fn set_night_light(on: bool) {
    let Some((_, saved)) = stored_night() else { return };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // Windows only takes a state newer than the one it has, in whole seconds.
    let data = night_blob(on, now.max(saved + 1));
    // SAFETY: the buffer is as big as said and outlives the call.
    let _ = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            NIGHT_KEY,
            NIGHT_VALUE,
            REG_BINARY.0,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
    };
}

fn topology(display: Display) -> SET_DISPLAY_CONFIG_FLAGS {
    match display {
        Display::Main => SDC_TOPOLOGY_INTERNAL,
        Display::Duplicate => SDC_TOPOLOGY_CLONE,
        Display::Extend => SDC_TOPOLOGY_EXTEND,
        Display::Second => SDC_TOPOLOGY_EXTERNAL,
    }
}

fn query(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
    now: Option<*mut DISPLAYCONFIG_TOPOLOGY_ID>,
) -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    let (mut paths, mut modes) = (0, 0);
    // SAFETY: the buffers have the sizes Windows asked for and outlive the calls.
    unsafe {
        if GetDisplayConfigBufferSizes(flags, &mut paths, &mut modes) != ERROR_SUCCESS {
            return None;
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        let said = QueryDisplayConfig(flags, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), now);
        path.truncate(paths as usize);
        (said == ERROR_SUCCESS).then_some(path)
    }
}

/// `None` with a single screen plugged in: there is nothing to choose.
pub fn display() -> Option<Display> {
    let mut screens: Vec<_> = query(QDC_ALL_PATHS, None)?
        .iter()
        .map(|p| &p.targetInfo)
        .filter(|t| t.targetAvailable.as_bool())
        .map(|t| (t.adapterId.HighPart, t.adapterId.LowPart, t.id))
        .collect();
    screens.sort_unstable();
    screens.dedup();
    if screens.len() < 2 {
        return None;
    }
    let mut now = DISPLAYCONFIG_TOPOLOGY_ID::default();
    query(QDC_DATABASE_CURRENT, Some(&mut now))?;
    // The same bits are used to read and to write.
    Display::ALL.into_iter().find(|d| topology(*d).0 == now.0 as u32)
}

pub fn set_display(display: Display) {
    // SAFETY: no buffers.
    unsafe {
        SetDisplayConfig(None, None, topology(display) | SDC_APPLY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_light_state_survives_a_round_trip() {
        for on in [true, false] {
            assert_eq!(parse_night(&night_blob(on, 1_766_432_000)), Some((on, 1_766_432_000)));
        }
        assert_eq!(parse_night(&NIGHT_UNUSED), Some((false, 0)));
    }

    #[test]
    fn unknown_night_light_formats_are_left_alone() {
        let mut other = night_blob(true, 1_766_432_000);
        other[18] = 0x20;
        assert_eq!(parse_night(&other), None);
        assert_eq!(parse_night(&other[..12]), None);
        assert_eq!(parse_night(b""), None);
    }

    #[test]
    fn varints_put_the_low_bits_first() {
        assert_eq!(varint(5), [0x05]);
        assert_eq!(varint(300), [0xAC, 0x02]);
    }
}
