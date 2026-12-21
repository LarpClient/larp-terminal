// Pakuje zbudowany program do środka instalatora i dodaje ikonę.
// Najpierw trzeba zbudować aplikację: `cargo build --release` w folderze wyżej.
use std::path::PathBuf;

fn main() {
    let app = PathBuf::from("../target/release/larp-terminal.exe");
    println!("cargo:rerun-if-changed={}", app.display());
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    let bytes = std::fs::read(&app).expect("brak ../target/release/larp-terminal.exe: najpierw zbuduj aplikację");

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.deflate");
    let file = std::fs::File::create(out).unwrap();
    let mut packer = flate2::write::DeflateEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut packer, &bytes).unwrap();
    packer.finish().unwrap();
    println!("cargo:rustc-env=APP_SIZE_KB={}", bytes.len() / 1024);

    let mut res = winresource::WindowsResource::new();
    res.set_icon("../assets/icon.ico");
    res.set("ProductName", "Larp Terminal");
    res.set("FileDescription", "Instalator Larp Terminal");
    res.compile().expect("nie udało się dodać ikony");
}
