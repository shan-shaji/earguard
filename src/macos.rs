//! Reads the default output device through CoreAudio.

use crate::{Output, name_looks_like_headphones};
use std::ffi::{CStr, c_char, c_void};
use std::ptr;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        id: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetCString(s: *const c_void, buf: *mut c_char, len: isize, encoding: u32) -> u8;
    fn CFRelease(cf: *const c_void);
}

const fn code(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const SYSTEM_OBJECT: u32 = 1;
const GLOBAL: u32 = code(b"glob");
const OUTPUT: u32 = code(b"outp");
const UTF8: u32 = 0x0800_0100;

/// Plain-old-data types that CoreAudio properties are read into.
trait Pod: Copy + Default {}
impl Pod for u32 {}
impl Pod for f32 {}
impl Pod for usize {}

fn get<T: Pod>(id: u32, selector: &[u8; 4], scope: u32, element: u32) -> Option<T> {
    get_with(id, selector, scope, element, T::default())
}

/// Like `get`, for conversion properties that also take an input value.
fn get_with<T: Pod>(id: u32, selector: &[u8; 4], scope: u32, element: u32, input: T) -> Option<T> {
    let address = Address { selector: code(selector), scope, element };
    let mut value = input;
    let mut size = size_of::<T>() as u32;
    // SAFETY: `value` is writable for `size` bytes and any bit pattern is valid for T.
    let status = unsafe {
        AudioObjectGetPropertyData(id, &address, 0, ptr::null(), &mut size, (&raw mut value).cast())
    };
    (status == 0 && size as usize == size_of::<T>()).then_some(value)
}

fn device_name(id: u32) -> Option<String> {
    let s = get::<usize>(id, b"lnam", GLOBAL, 0).filter(|p| *p != 0)? as *const c_void;
    let mut buf = [0 as c_char; 512];
    // SAFETY: `s` is a CFString we own, released once; `buf` is NUL-terminated on success.
    unsafe {
        let ok = CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0;
        CFRelease(s);
        ok.then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
    }
}

fn is_bluetooth(id: u32) -> bool {
    get::<u32>(id, b"tran", GLOBAL, 0).is_some_and(|t| t == code(b"blue") || t == code(b"blea"))
}

/// Volume in dB: the main control, or the louder of the left/right channels.
fn gain_db(id: u32) -> Option<f64> {
    let bluetooth = is_bluetooth(id);
    let read = |element| {
        if !bluetooth {
            return get::<f32>(id, b"vold", OUTPUT, element);
        }
        // Bluetooth headsets apply the volume themselves, so macOS always reports
        // 0 dB for them. Convert the slider position instead.
        let slider = get::<f32>(id, b"volm", OUTPUT, element)?;
        if slider <= 0.0 {
            return Some(f32::NEG_INFINITY);
        }
        get_with(id, b"v2db", OUTPUT, element, slider).or(Some(60.0 * slider.log10()))
    };
    let db = read(0).or_else(|| [read(1), read(2)].into_iter().flatten().reduce(f32::max));
    db.map(f64::from)
}

fn is_headphones(id: u32, name: &str) -> bool {
    if is_bluetooth(id) {
        // Bluetooth does not say which kind of device it is; most are headphones.
        return !name.to_lowercase().contains("speaker");
    }
    get::<u32>(id, b"ssrc", OUTPUT, 0) == Some(code(b"hdpn")) || name_looks_like_headphones(name)
}

pub fn read() -> Result<Option<Output>, String> {
    let id = get::<u32>(SYSTEM_OBJECT, b"dOut", GLOBAL, 0)
        .ok_or("cannot read the default output device")?;
    if id == 0 {
        return Ok(None);
    }
    let name = device_name(id).unwrap_or_else(|| "Unknown device".into());
    Ok(Some(Output {
        headphones: is_headphones(id, &name),
        playing: get::<u32>(id, b"gone", GLOBAL, 0).unwrap_or(0) != 0,
        muted: get::<u32>(id, b"mute", OUTPUT, 0).unwrap_or(0) != 0,
        gain_db: gain_db(id),
        name,
    }))
}
