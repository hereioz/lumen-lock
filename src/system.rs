// Startup entry in the registry, and the move from the app's old name.
use crate::gfx::wide;
use crate::settings;
use std::ptr::null_mut;
use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("LumenLock");
const OLD_NAME: PCWSTR = w!("LedGuard");

fn has_entry(name: PCWSTR) -> bool {
	unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, name, RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut()) == 0 }
}

pub fn is_startup() -> bool {
	has_entry(NAME)
}

pub fn set_startup(on: bool) {
	unsafe {
		if on {
			let Ok(exe) = std::env::current_exe() else { return };
			let cmd = wide(&format!("\"{}\" --tray", exe.display()));
			RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, NAME, REG_SZ, cmd.as_ptr().cast(), cmd.len() as u32 * 2);
		} else {
			delete_entry(NAME);
		}
	}
}

unsafe fn delete_entry(name: PCWSTR) {
	let mut k = null_mut();
	if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut k) == 0 {
		RegDeleteValueW(k, name);
		RegCloseKey(k);
	}
}

// The app used to be called LED Guard: carry over its settings and startup entry.
pub fn migrate_from_led_guard() {
	let new = settings::path();
	let old = settings::app_data("LedGuard").join("settings.txt");
	if let Some(dir) = new.parent() {
		_ = std::fs::create_dir_all(dir);
	}
	if !new.exists() && old.exists() {
		_ = std::fs::copy(old, new);
	}
	if has_entry(OLD_NAME) {
		unsafe { delete_entry(OLD_NAME) };
		set_startup(true);
	}
}
