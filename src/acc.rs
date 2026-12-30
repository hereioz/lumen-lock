// Tells screen readers what the custom-drawn controls are (role, state, value).
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Accessibility::NotifyWinEvent;

const CLSID: GUID = GUID::from_u128(0xb5f8350b_0548_48b1_a6ee_88bd00b4a5e7);
const IID: GUID = GUID::from_u128(0x6e26e776_04f0_495d_80e4_3330352e3169);
const PROP_ROLE: GUID = GUID::from_u128(0xcb905ff2_7bd1_4c05_b3c8_e6c241364d70);
const PROP_STATE: GUID = GUID::from_u128(0xa8d4d5b0_0a21_42d0_a5c0_514e984f457b);
const PROP_VALUE: GUID = GUID::from_u128(0x123fe443_211a_4615_9527_c45a7e93717a);

pub const ROLE_BUTTON: i32 = 0x2B;
pub const ROLE_CHECK: i32 = 0x2C;
pub const ROLE_SLIDER: i32 = 0x33;
const STATE_FOCUSED: i32 = 0x4;
const STATE_CHECKED: i32 = 0x10;
const STATE_FOCUSABLE: i32 = 0x100000;
const EVENT_STATE: u32 = 0x800A;
const EVENT_VALUE: u32 = 0x800E;
const CLIENT: i32 = -4;

#[repr(C)]
struct Variant {
	vt: u16,
	reserved: [u16; 3],
	val: i64,
	pad: i64,
}

// IAccPropServices, only the methods used here.
#[repr(C)]
struct Vtbl {
	unused: [usize; 6],
	set_hwnd_prop: unsafe extern "system" fn(*mut Services, HWND, u32, u32, GUID, Variant) -> i32,
	set_hwnd_prop_str: unsafe extern "system" fn(*mut Services, HWND, u32, u32, GUID, *const u16) -> i32,
}

#[repr(C)]
struct Services {
	vtbl: *const Vtbl,
}

thread_local!(static SERVICES: Cell<*mut Services> = const { Cell::new(null_mut()) });

pub fn startup() {
	unsafe {
		CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
		let mut p: *mut c_void = null_mut();
		if CoCreateInstance(&CLSID, null_mut(), CLSCTX_INPROC_SERVER, &IID, &mut p) >= 0 {
			SERVICES.set(p.cast());
		}
	}
}

fn set_int(hwnd: HWND, prop: GUID, val: i32) {
	let p = SERVICES.get();
	if !p.is_null() {
		let v = Variant { vt: 3, reserved: [0; 3], val: val as i64, pad: 0 };
		unsafe { ((*(*p).vtbl).set_hwnd_prop)(p, hwnd, CLIENT as u32, 0, prop, v) };
	}
}

pub fn role(hwnd: HWND, role: i32) {
	set_int(hwnd, PROP_ROLE, role);
}

pub fn checked(hwnd: HWND, on: bool, focused: bool) {
	let state = STATE_FOCUSABLE | if on { STATE_CHECKED } else { 0 } | if focused { STATE_FOCUSED } else { 0 };
	set_int(hwnd, PROP_STATE, state);
	unsafe { NotifyWinEvent(EVENT_STATE, hwnd, CLIENT, 0) };
}

pub fn value(hwnd: HWND, text: &str) {
	let p = SERVICES.get();
	if !p.is_null() {
		let w = crate::gfx::wide(text);
		unsafe { ((*(*p).vtbl).set_hwnd_prop_str)(p, hwnd, CLIENT as u32, 0, PROP_VALUE, w.as_ptr()) };
	}
	unsafe { NotifyWinEvent(EVENT_VALUE, hwnd, CLIENT, 0) };
}
