// Settings live in %AppData%\LumenLock\settings.txt, in the same format as every earlier version.
use crate::color::Rgb;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
	pub interval: u32,
	pub color: Rgb,
	pub last_color: Rgb,
	pub guard: bool,
	pub rainbow: bool,
	pub brightness: u32,
}

impl Default for Settings {
	fn default() -> Self {
		Settings { interval: 1000, color: 0, last_color: 0x0000FF, guard: true, rainbow: false, brightness: 100 }
	}
}

impl Settings {
	// Applies the keys found in `text`. Missing or invalid ones keep their current value.
	pub fn merge(&mut self, text: &str) {
		for line in text.trim_start_matches('\u{feff}').lines() {
			let Some((key, val)) = line.split_once('=') else { continue };
			let val = val.trim();
			let hex = u32::from_str_radix(val, 16).ok();
			let num = val.parse::<i64>().ok();
			match key.trim() {
				"interval" => self.interval = num.map_or(self.interval, |n| n.clamp(100, 60000) as u32),
				"color" => self.color = hex.map_or(self.color, |c| c & 0xFFFFFF),
				"lastcolor" => self.last_color = hex.map(|c| c & 0xFFFFFF).filter(|c| *c != 0).unwrap_or(self.last_color),
				"guard" => self.guard = val == "1",
				"rainbow" => self.rainbow = val == "1",
				"brightness" => self.brightness = num.map_or(self.brightness, |n| n.clamp(0, 100) as u32),
				_ => {}
			}
		}
	}

	pub fn to_text(&self) -> String {
		let lines = [
			"# Lumen Lock settings. You can edit this while the app runs; it reloads on save.".to_string(),
			"# interval  = milliseconds between resends of the colour (100 - 60000, default 1000)".into(),
			"# color     = light bar colour as RRGGBB hex, 000000 = off".into(),
			"# lastcolor = colour that \"Turn light on\" restores".into(),
			"# guard     = 1 to keep re-applying the colour, 0 to leave the light alone".into(),
			"# rainbow   = 1 to cycle through every colour while the light is on".into(),
			"# brightness = 0 - 100 (percent), scales the colour or rainbow".into(),
			format!("interval={}", self.interval),
			format!("color={:06X}", self.color),
			format!("lastcolor={:06X}", self.last_color),
			format!("guard={}", self.guard as u8),
			format!("rainbow={}", self.rainbow as u8),
			format!("brightness={}", self.brightness),
		];
		lines.join("\r\n") + "\r\n"
	}
}

pub fn app_data(folder: &str) -> PathBuf {
	PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(folder)
}

pub fn path() -> PathBuf {
	app_data("LumenLock").join("settings.txt")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn round_trips() {
		let s = Settings { interval: 250, color: 0x12AB00, last_color: 0xFF, guard: false, rainbow: true, brightness: 40 };
		let mut back = Settings::default();
		back.merge(&s.to_text());
		assert_eq!(back, s);
	}

	#[test]
	fn bad_values_are_clamped_or_ignored() {
		let mut s = Settings::default();
		s.merge("\u{feff}interval=5\ncolor=zz\nlastcolor=000000\nbrightness=900\nnonsense\n# color=FFFFFF");
		assert_eq!(s, Settings { interval: 100, ..Settings::default() });
		s.merge("brightness=-4");
		assert_eq!(s.brightness, 0);
	}
}
