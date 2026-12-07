use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use image::ExtendedColorType;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};

const PRODUCT_NAME: &str = "GiliGili";
const BINARY_NAME: &str = env!("CARGO_PKG_NAME");

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=logo.svg");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR"));
    let version = env!("CARGO_PKG_VERSION");
    fs::write(out_dir.join("release-version"), version).expect("write release version");

    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => write_macos_iconset(&out_dir, &load_logo()),
        Ok("windows") => {
            if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
                const STACK_RESERVE: u32 = 16 * 1024 * 1024;
                println!("cargo::rustc-link-arg-bin={BINARY_NAME}=-Wl,--stack,{STACK_RESERVE}");
            }
            write_windows_resources(&out_dir, &load_logo(), version);
        }
        _ => {}
    }
}

fn load_logo() -> Tree {
    Tree::from_data(include_bytes!("logo.svg"), &Options::default()).expect("parse logo.svg")
}

fn render_png(logo: &Tree, size: u32) -> Vec<u8> {
    let mut pixmap = Pixmap::new(size, size).expect("allocate icon pixmap");
    let width = logo.size().width();
    let height = logo.size().height();
    let edge = size as f32;
    let scale = edge / width.max(height);
    let transform = Transform::from_scale(scale, scale)
        .post_translate((edge - width * scale) / 2.0, (edge - height * scale) / 2.0);
    resvg::render(logo, transform, &mut pixmap.as_mut());
    pixmap.encode_png().expect("encode icon PNG")
}

fn write_macos_iconset(out_dir: &Path, logo: &Tree) {
    let iconset = out_dir.join(format!("{PRODUCT_NAME}.iconset"));
    fs::create_dir_all(&iconset).expect("create macOS iconset");
    for size in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let path = iconset.join(format!("icon_{size}x{size}{suffix}.png"));
            fs::write(path, render_png(logo, size * scale)).expect("write macOS icon PNG");
        }
    }
}

fn write_windows_resources(out_dir: &Path, logo: &Tree, version: &str) {
    const ICON_FILE: &str = "giligili.ico";
    let frames = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256].map(|size| {
        IcoFrame::with_encoded(render_png(logo, size), size, size, ExtendedColorType::Rgba8)
            .expect("create Windows icon frame")
    });
    let ico = File::create(out_dir.join(ICON_FILE)).expect("create Windows icon");
    IcoEncoder::new(ico)
        .encode_images(&frames)
        .expect("write Windows icon");

    for size in [44, 50, 150] {
        let path = out_dir.join(format!("msix-logo-{size}.png"));
        fs::write(path, render_png(logo, size)).expect("write MSIX logo PNG");
    }

    let [major, minor, patch] = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
    ]
    .map(|part| {
        part.parse::<u16>()
            .expect("Windows version component must fit in 16 bits")
    });
    let resource = format!(
        r#"LANGUAGE 9, 1
1 ICON "{ICON_FILE}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x00040004L
FILETYPE 0x00000001L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "FileDescription", "{PRODUCT_NAME}\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "ProductName", "{PRODUCT_NAME}\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    let rc = out_dir.join("giligili.rc");
    fs::write(&rc, resource).expect("write Windows resource script");
    embed_resource::compile_for(rc, [BINARY_NAME], embed_resource::NONE)
        .manifest_required()
        .expect("embed Windows icon and version resources");
}
