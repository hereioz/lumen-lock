#![windows_subsystem = "windows"]
// Lumen Lock: keeps a PS4 controller's light bar off, or locked to a colour.
//
// Two threads matter: this one owns the windows, `led_loop` talks to the controller.
// They share the atomics in `state` and the loop reports back with WM_TICK.
mod acc;
mod app;
mod color;
mod controls;
mod ds4;
mod gfx;
mod picker;
mod settings;
mod state;
mod system;

use std::ptr::null;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

fn main() {
	unsafe {
		let _mutex = CreateMutexW(null(), 1, w!("LumenLock.SingleInstance"));
		if GetLastError() == ERROR_ALREADY_EXISTS {
			// Ask the running copy to show itself.
			AllowSetForegroundWindow(ASFW_ANY);
			let ev = OpenEventW(EVENT_MODIFY_STATE, 0, w!("LumenLock.Show"));
			if !ev.is_null() {
				SetEvent(ev);
			}
			return;
		}
	}
	let in_tray = std::env::args().any(|a| a == "--tray");
	system::migrate_from_led_guard();
	gfx::startup();
	acc::startup();
	app::run(!in_tray);
}
