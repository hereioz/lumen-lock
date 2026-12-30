// Embeds the icon, version info and manifest (per-monitor DPI, themed controls).
fn main() {
	println!("cargo:rerun-if-changed=src/app.ico");
	println!("cargo:rerun-if-changed=src/app.manifest");
	let mut res = winresource::WindowsResource::new();
	res.set_icon_with_id("src/app.ico", "1")
		.set_manifest_file("src/app.manifest")
		.set("ProductName", "Lumen Lock")
		.set("FileDescription", "Lumen Lock")
		.set("OriginalFilename", "LumenLock.exe")
		.set("LegalCopyright", "MIT License");
	res.compile().expect("could not embed resources");
}
