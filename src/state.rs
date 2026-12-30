// What the light should do. Written by the window, read by the controller loop.
use crate::color::{from_hsv, scale, Rgb};
use crate::ds4::Controllers;
use crate::settings::Settings;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::time::Instant;
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

pub static GUARD: AtomicBool = AtomicBool::new(true);
pub static RAINBOW: AtomicBool = AtomicBool::new(false);
pub static COLOR: AtomicU32 = AtomicU32::new(0); // 0 = off
pub static LAST_COLOR: AtomicU32 = AtomicU32::new(0x0000FF); // "Turn light on" goes back to this
pub static BRIGHTNESS: AtomicU32 = AtomicU32::new(100);
pub static INTERVAL: AtomicU32 = AtomicU32::new(1000);
static RESTORE: AtomicBool = AtomicBool::new(false);
static WAKE: AtomicIsize = AtomicIsize::new(0);

const RAINBOW_TICK_MS: u32 = 40; // ~25 updates a second keeps the fade smooth
const RAINBOW_CYCLE_MS: f32 = 8000.0; // one trip round the colour wheel
const DEFAULT_BLUE: Rgb = 0x000040; // what the controller shows by itself

pub fn guard() -> bool {
	GUARD.load(Relaxed)
}
pub fn rainbow() -> bool {
	RAINBOW.load(Relaxed)
}
pub fn color() -> Rgb {
	COLOR.load(Relaxed)
}
pub fn brightness() -> u32 {
	BRIGHTNESS.load(Relaxed)
}
// Rainbow only runs while the light is on and locked.
pub fn cycling() -> bool {
	rainbow() && guard() && color() != 0
}

pub fn snapshot() -> Settings {
	Settings {
		interval: INTERVAL.load(Relaxed),
		color: color(),
		last_color: LAST_COLOR.load(Relaxed),
		guard: guard(),
		rainbow: rainbow(),
		brightness: brightness(),
	}
}

pub fn apply(s: &Settings) {
	INTERVAL.store(s.interval, Relaxed);
	COLOR.store(s.color, Relaxed);
	LAST_COLOR.store(s.last_color, Relaxed);
	GUARD.store(s.guard, Relaxed);
	RAINBOW.store(s.rainbow, Relaxed);
	BRIGHTNESS.store(s.brightness, Relaxed);
}

// Hands the light back: the loop sends the controller's usual blue once.
pub fn restore_light() {
	RESTORE.store(true, Relaxed);
}

pub fn init_wake() {
	WAKE.store(unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) } as isize, Relaxed);
}

// Makes the loop apply a change now instead of at the next interval.
pub fn wake() {
	unsafe { SetEvent(WAKE.load(Relaxed) as _) };
}

// The controller can't report its light colour, so the loop simply re-sends it on a timer.
pub fn led_loop(report: impl Fn(crate::ds4::Status, Rgb)) {
	let mut pads = Controllers::default();
	let mut hue = 0.0f32;
	let mut last = Instant::now();
	loop {
		let cycling = cycling();
		if cycling {
			hue = (hue + 360.0 * last.elapsed().as_secs_f32() * 1000.0 / RAINBOW_CYCLE_MS) % 360.0;
		}
		last = Instant::now();
		if RESTORE.swap(false, Relaxed) && !guard() {
			let mut st = pads.update(Some(DEFAULT_BLUE));
			st.wrote = false;
			report(st, 0);
		} else {
			let c = if cycling { from_hsv(hue, 1.0, 1.0) } else { color() };
			report(pads.update(guard().then(|| scale(c, brightness()))), c);
		}
		let wait = if cycling { RAINBOW_TICK_MS } else { INTERVAL.load(Relaxed) };
		unsafe { WaitForSingleObject(WAKE.load(Relaxed) as _, wait) };
	}
}
