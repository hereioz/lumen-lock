// Finds DualShock 4 controllers, writes the light bar colour and reads the battery, over USB or Bluetooth.
use crate::color::{parts, Rgb};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Conn {
	None,
	Usb,
	Bluetooth,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
	pub level: u8,
	pub charging: bool,
}

pub struct Status {
	pub conn: Conn,
	pub wrote: bool,
	pub battery: Option<Battery>,
}

const SONY: u16 = 0x054C;
const PIDS: [u16; 3] = [0x05C4, 0x09CC, 0x0BA0]; // DS4 v1, DS4 v2, wireless adapter
const USB_LEN: usize = 32;
const BT_LEN: usize = 78;
const RESCAN: Duration = Duration::from_millis(900);
const BATTERY_EVERY: Duration = Duration::from_secs(5);
const BATTERY_RETRY: Duration = Duration::from_secs(1);

struct Handle(HANDLE);

impl Handle {
	fn open(path: &[u16], access: u32, flags: u32) -> Option<Handle> {
		let h = unsafe {
			CreateFileW(path.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, flags, null_mut())
		};
		(h != INVALID_HANDLE_VALUE).then_some(Handle(h))
	}
}

impl Drop for Handle {
	fn drop(&mut self) {
		unsafe { CloseHandle(self.0) };
	}
}

struct Device {
	path: Vec<u16>,
	conn: Conn,
	out_len: usize,
}

// Remembers which controllers were found so fast rainbow updates don't list every HID device each time.
// Handles are opened per write, never kept, so other apps can still take the controller.
#[derive(Default)]
pub struct Controllers {
	found: Vec<Device>,
	scanned: Option<Instant>,
	battery: Option<Battery>,
	battery_due: Option<Instant>,
}

impl Controllers {
	// `color` = None only detects.
	pub fn update(&mut self, color: Option<Rgb>) -> Status {
		if self.scanned.is_none_or(|t| t.elapsed() >= RESCAN) {
			self.found = scan();
			self.scanned = Some(Instant::now());
		}
		let mut wrote = false;
		if let Some(c) = color {
			for d in &self.found {
				let ok = d.write(c);
				wrote |= ok;
				if !ok {
					self.scanned = None; // probably unplugged: look again next time
				}
			}
		}

		let best = self.found.iter().find(|d| d.conn == Conn::Usb).or(self.found.first());
		let Some(best) = best else {
			(self.battery, self.battery_due) = (None, None);
			return Status { conn: Conn::None, wrote, battery: None };
		};
		if self.battery_due.is_none_or(|t| Instant::now() >= t) {
			// Bluetooth sends full reports only after our first write, so retry sooner until one arrives.
			let read = read_battery(&best.path);
			self.battery_due = Some(Instant::now() + if read.is_some() { BATTERY_EVERY } else { BATTERY_RETRY });
			self.battery = read.unwrap_or(self.battery);
		}
		Status { conn: best.conn, wrote, battery: self.battery }
	}
}

impl Device {
	fn write(&self, c: Rgb) -> bool {
		let Some(h) = Handle::open(&self.path, GENERIC_READ | GENERIC_WRITE, 0) else { return false };
		if self.conn == Conn::Usb {
			return write_file(&h, &usb_report(c));
		}
		// Exact size first; if Windows insists on the declared output length, pad to it;
		// last resort is the control channel.
		let rep = bt_report(c);
		if write_file(&h, &rep) {
			return true;
		}
		if self.out_len > BT_LEN {
			let mut padded = vec![0u8; self.out_len];
			padded[..BT_LEN].copy_from_slice(&rep);
			if write_file(&h, &padded) {
				return true;
			}
		}
		unsafe { HidD_SetOutputReport(h.0, rep.as_ptr().cast(), BT_LEN as u32) != Default::default() }
	}
}

fn write_file(h: &Handle, data: &[u8]) -> bool {
	let mut n = 0;
	unsafe { WriteFile(h.0, data.as_ptr(), data.len() as u32, &mut n, null_mut()) != 0 }
}

fn usb_report(c: Rgb) -> [u8; USB_LEN] {
	let (r, g, b) = parts(c);
	let mut rep = [0u8; USB_LEN];
	rep[0] = 0x05;
	rep[1] = 0x06; // light bar + flash fields only (rumble left alone)
	rep[6..9].copy_from_slice(&[r as u8, g as u8, b as u8]);
	rep
}

// Same fields shifted by 2, plus a CRC-32 at the end.
fn bt_report(c: Rgb) -> [u8; BT_LEN] {
	let (r, g, b) = parts(c);
	let mut rep = [0u8; BT_LEN];
	rep[0] = 0x11;
	rep[1] = 0xC0; // HID report + CRC present
	rep[3] = 0x06;
	rep[8..11].copy_from_slice(&[r as u8, g as u8, b as u8]);
	let crc = !crc32(&rep[..BT_LEN - 4], crc32(&[0xA2], !0));
	rep[BT_LEN - 4..].copy_from_slice(&crc.to_le_bytes());
	rep
}

// Raw CRC-32 step (no final inversion) so it can be chained.
fn crc32(data: &[u8], crc: u32) -> u32 {
	data.iter().fold(crc, |crc, &x| {
		(0..8).fold(crc ^ x as u32, |c, _| if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 })
	})
}

fn scan() -> Vec<Device> {
	let mut found = Vec::new();
	unsafe {
		let mut hid = std::mem::zeroed();
		HidD_GetHidGuid(&mut hid);
		let set = SetupDiGetClassDevsW(&hid, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
		if set as isize == -1 {
			return found;
		}
		for i in 0.. {
			let mut d: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
			d.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
			if SetupDiEnumDeviceInterfaces(set, null(), &hid, i, &mut d) == 0 {
				break;
			}
			found.extend(device_path(set, &d).and_then(|p| identify(p)));
		}
		SetupDiDestroyDeviceInfoList(set);
	}
	found
}

unsafe fn device_path(set: HDEVINFO, d: &SP_DEVICE_INTERFACE_DATA) -> Option<Vec<u16>> {
	let mut need = 0;
	SetupDiGetDeviceInterfaceDetailW(set, d, null_mut(), 0, &mut need, null_mut());
	if need < 8 {
		return None;
	}
	let mut buf = vec![0u32; (need as usize).div_ceil(4) + 1]; // u32 keeps the struct aligned
	buf[0] = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
	if SetupDiGetDeviceInterfaceDetailW(set, d, buf.as_mut_ptr().cast(), need, null_mut(), null_mut()) == 0 {
		return None;
	}
	// The path starts right after the 4-byte cbSize field.
	let mut path: Vec<u16> = buf[1..].iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).take_while(|c| *c != 0).collect();
	path.push(0);
	Some(path)
}

// Checks vendor/product through HID attributes, so USB and Bluetooth paths both match.
unsafe fn identify(path: Vec<u16>) -> Option<Device> {
	let h = Handle::open(&path, 0, 0)?;
	let mut a: HIDD_ATTRIBUTES = std::mem::zeroed();
	a.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
	if HidD_GetAttributes(h.0, &mut a) == Default::default() || a.VendorID != SONY || !PIDS.contains(&a.ProductID) {
		return None;
	}
	let mut pp = Default::default();
	if HidD_GetPreparsedData(h.0, &mut pp) == Default::default() {
		return None;
	}
	let mut caps: HIDP_CAPS = std::mem::zeroed();
	HidP_GetCaps(pp, &mut caps);
	HidD_FreePreparsedData(pp);
	let out_len = caps.OutputReportByteLength as usize;
	let conn = match out_len {
		USB_LEN => Conn::Usb,
		n if n >= BT_LEN => Conn::Bluetooth,
		_ => return None,
	};
	Some(Device { path, conn, out_len })
}

// Reads input reports until one carries the status byte. Overlapped, so a silent device can't hang the loop.
// Outer None = nothing read; inner None = the controller reported a battery fault.
fn read_battery(path: &[u16]) -> Option<Option<Battery>> {
	let h = Handle::open(path, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED)?;
	let deadline = Instant::now() + Duration::from_millis(300);
	unsafe {
		let ev = Handle(CreateEventW(null(), 1, 0, null()));
		if ev.0.is_null() {
			return None;
		}
		let mut buf = [0u8; 1024];
		for _ in 0..8 {
			let left = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
			if left == 0 {
				break;
			}
			let mut ovl: OVERLAPPED = std::mem::zeroed();
			ovl.hEvent = ev.0;
			let mut n = 0;
			if ReadFile(h.0, buf.as_mut_ptr(), buf.len() as u32, null_mut(), &mut ovl) == 0 {
				if GetLastError() != ERROR_IO_PENDING {
					return None;
				}
				if WaitForSingleObject(ev.0, left) != WAIT_OBJECT_0 {
					CancelIoEx(h.0, &ovl);
					GetOverlappedResult(h.0, &ovl, &mut n, 1); // wait for the cancel before the buffer goes away
					return None;
				}
			}
			if GetOverlappedResult(h.0, &ovl, &mut n, 1) == 0 {
				return None;
			}
			if let Some(st) = status_byte(&buf[..n as usize]) {
				return Some(parse_battery(st));
			}
		}
	}
	None
}

fn status_byte(rep: &[u8]) -> Option<u8> {
	match rep {
		[0x01, ..] if rep.len() >= 64 => Some(rep[30]),
		[0x11, ..] if rep.len() >= BT_LEN => Some(rep[32]),
		_ => None, // reduced Bluetooth report without status
	}
}

// Low nibble = level, bit 4 = cable plugged in (same decoding as the Linux driver).
fn parse_battery(st: u8) -> Option<Battery> {
	let step = st & 0x0F;
	let level = if step < 10 { step * 10 + 5 } else { 100 };
	match (st & 0x10 != 0, step) {
		(false, _) => Some(Battery { level, charging: false }),
		(true, 0..=10) => Some(Battery { level, charging: true }),
		(true, 11) => Some(Battery { level, charging: false }),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn crc_matches_standard_check_value() {
		assert_eq!(!crc32(b"123456789", !0), 0xCBF43926);
	}

	#[test]
	fn reports_put_the_colour_in_the_right_bytes() {
		let u = usb_report(0x112233);
		assert_eq!((u[0], u[1], &u[6..9]), (0x05, 0x06, &[0x11, 0x22, 0x33][..]));
		let b = bt_report(0x112233);
		assert_eq!((b[0], b[1], b[3], &b[8..11]), (0x11, 0xC0, 0x06, &[0x11, 0x22, 0x33][..]));
		// A CRC over data plus its own checksum always leaves this constant.
		assert_eq!(crc32(&b, crc32(&[0xA2], !0)), 0xDEBB20E3);
	}

	#[test]
	fn battery_levels() {
		let b = |level, charging| Some(Battery { level, charging });
		assert_eq!(parse_battery(0x05), b(55, false));
		assert_eq!(parse_battery(0x0A), b(100, false));
		assert_eq!(parse_battery(0x15), b(55, true));
		assert_eq!(parse_battery(0x1A), b(100, true));
		assert_eq!(parse_battery(0x1B), b(100, false));
		assert_eq!(parse_battery(0x1E), None);
	}

	#[test]
	fn short_bluetooth_report_has_no_status() {
		assert_eq!(status_byte(&[0x01; 10]), None);
	}

	// Needs a real controller and changes nothing: cargo test -- --ignored --nocapture
	#[test]
	#[ignore]
	fn live_controller() {
		let mut pads = Controllers::default();
		let st = pads.update(None);
		println!("{:?}, battery {:?}, {} device(s)", st.conn, st.battery, pads.found.len());
		assert_ne!(st.conn, Conn::None, "no controller found");
	}
}
