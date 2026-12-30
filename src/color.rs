// Colours are plain 0xRRGGBB values; 0 means the light is off.
pub type Rgb = u32;

pub const fn rgb(r: u32, g: u32, b: u32) -> Rgb {
	r << 16 | g << 8 | b
}

pub fn parts(c: Rgb) -> (u32, u32, u32) {
	(c >> 16 & 255, c >> 8 & 255, c & 255)
}

pub mod theme {
	use super::{rgb, Rgb};
	pub const BG: Rgb = rgb(17, 19, 24);
	pub const CARD: Rgb = rgb(26, 29, 36);
	pub const BORDER: Rgb = rgb(38, 42, 51);
	pub const TEXT: Rgb = rgb(232, 234, 237);
	pub const SUB: Rgb = rgb(139, 145, 156);
	pub const FAINT: Rgb = rgb(100, 106, 116);
	pub const ACCENT: Rgb = rgb(61, 123, 255);
	pub const TRACK: Rgb = rgb(52, 57, 68);
	pub const UNLIT: Rgb = rgb(36, 40, 48);
	pub const GREEN: Rgb = rgb(52, 199, 123);
	pub const AMBER: Rgb = rgb(240, 173, 60);
	pub const RED: Rgb = rgb(240, 82, 82);
	pub const SLASH: Rgb = rgb(220, 80, 80);
	pub const WHITE: Rgb = rgb(255, 255, 255);
	pub const BLACK: Rgb = 0;
}

pub fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
	let (ar, ag, ab) = parts(a);
	let (br, bg, bb) = parts(b);
	let mix = |x: u32, y: u32| (x as f32 + (y as f32 - x as f32) * t) as u32;
	rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
}

// Brightness scales each channel; the colour's hue stays the same.
pub fn scale(c: Rgb, pct: u32) -> Rgb {
	let (r, g, b) = parts(c);
	rgb(r * pct / 100, g * pct / 100, b * pct / 100)
}

pub fn from_hsv(h: f32, s: f32, v: f32) -> Rgb {
	let h = h.rem_euclid(360.0);
	let c = v * s;
	let x = c * (1.0 - (h / 60.0 % 2.0 - 1.0).abs());
	let m = v - c;
	let (r, g, b) = match (h / 60.0) as u32 {
		0 => (c, x, 0.0),
		1 => (x, c, 0.0),
		2 => (0.0, c, x),
		3 => (0.0, x, c),
		4 => (x, 0.0, c),
		_ => (c, 0.0, x),
	};
	let byte = |f: f32| ((f + m) * 255.0).round() as u32;
	rgb(byte(r), byte(g), byte(b))
}

pub fn to_hsv(c: Rgb) -> (f32, f32, f32) {
	let (r, g, b) = parts(c);
	let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
	let max = r.max(g).max(b);
	let d = max - r.min(g).min(b);
	let h = if d == 0.0 {
		0.0
	} else if max == r {
		60.0 * ((g - b) / d)
	} else if max == g {
		60.0 * ((b - r) / d + 2.0)
	} else {
		60.0 * ((r - g) / d + 4.0)
	};
	(h.rem_euclid(360.0), if max == 0.0 { 0.0 } else { d / max }, max)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hsv_round_trips() {
		for c in [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF, 0x000000, 0x8C00FF, 0x123456, 0xFF008C] {
			let (h, s, v) = to_hsv(c);
			assert_eq!(from_hsv(h, s, v), c, "{c:06X}");
		}
	}

	#[test]
	fn brightness_scales_channels() {
		assert_eq!(scale(0xFF8000, 100), 0xFF8000);
		assert_eq!(scale(0xFF8000, 50), 0x7F4000);
		assert_eq!(scale(0xFF8000, 0), 0);
	}
}
