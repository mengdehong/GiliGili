use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use resvg::tiny_skia::{NonZeroRect, Pixmap, Transform};
use resvg::usvg::{Options, Tree};

const PRODUCT_NAME: &str = "GiliGili";
const BINARY_NAME: &str = env!("CARGO_PKG_NAME");

fn main() -> Result<()> {
    println!("cargo::rerun-if-changed=build.rs");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").context("Cargo must set OUT_DIR")?);
    let version = env!("CARGO_PKG_VERSION");
    fs::write(out_dir.join("release-version"), version).context("write release version")?;

    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => {
            if env::var("PROFILE").as_deref() == Ok("debug") {
                println!("cargo::rustc-link-arg-bin={BINARY_NAME}=-Wl,-no_compact_unwind");
            }
            write_macos_iconset(&out_dir, &load_logo()?)?;
        }
        Ok("windows") => {
            const STACK_RESERVE: u32 = 16 * 1024 * 1024;
            if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
                println!("cargo::rustc-link-arg-bin={BINARY_NAME}=/STACK:{STACK_RESERVE}");
            } else {
                println!("cargo::rustc-link-arg-bin={BINARY_NAME}=-Wl,--stack,{STACK_RESERVE}");
            }
            write_windows_resources(&out_dir, &load_logo()?, version)?;
        }
        _ => {}
    }
    Ok(())
}

fn load_logo() -> Result<Tree> {
    let path = "../../../assets/brand/logo.svg";
    println!("cargo::rerun-if-changed={path}");
    Tree::from_data(&fs::read(path).context("read logo.svg")?, &Options::default())
        .context("parse logo.svg")
}

fn render_png(logo: &Tree, size: u32) -> Result<Vec<u8>> {
    render_logo(logo, size, logo.size().to_non_zero_rect(0.0, 0.0), 1.0)
}

fn render_shell_icon(logo: &Tree, size: u32) -> Result<Vec<u8>> {
    const ARTWORK_FILL: f32 = 0.92;
    render_logo(logo, size, logo.root().abs_layer_bounding_box(), ARTWORK_FILL)
}

fn render_logo(logo: &Tree, size: u32, bounds: NonZeroRect, fill: f32) -> Result<Vec<u8>> {
    let mut pixmap = Pixmap::new(size, size).context("allocate icon pixmap")?;
    let width = bounds.width();
    let height = bounds.height();
    let edge = size as f32;
    let scale = edge * fill / width.max(height);
    let transform = Transform::from_scale(scale, scale).post_translate(
        (edge - width * scale) / 2.0 - bounds.x() * scale,
        (edge - height * scale) / 2.0 - bounds.y() * scale,
    );
    resvg::render(logo, transform, &mut pixmap.as_mut());
    pixmap.encode_png().context("encode icon PNG")
}

fn write_macos_iconset(out_dir: &Path, logo: &Tree) -> Result<()> {
    let iconset = out_dir.join(format!("{PRODUCT_NAME}.iconset"));
    fs::create_dir_all(&iconset).context("create macOS iconset")?;
    for size in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let path = iconset.join(format!("icon_{size}x{size}{suffix}.png"));
            fs::write(&path, render_png(logo, size * scale)?)
                .with_context(|| format!("write {}", path.display()))?;
        }
    }
    Ok(())
}

fn windows_icon(logo: &Tree) -> Result<Vec<u8>> {
    const SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    const ENTRY_BYTES: usize = 16;
    let mut ico = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut pixels = Vec::new();
    let data_start = ico.len() + ENTRY_BYTES * SIZES.len();
    for size in SIZES {
        let png = render_shell_icon(logo, size)?;
        let edge = if size == 256 { 0 } else { u8::try_from(size)? };
        ico.extend([edge, edge, 0, 0, 0, 0, 32, 0]);
        ico.extend(u32::try_from(png.len())?.to_le_bytes());
        ico.extend(u32::try_from(data_start + pixels.len())?.to_le_bytes());
        pixels.extend(png);
    }
    ico.extend(pixels);
    Ok(ico)
}

fn write_windows_resources(out_dir: &Path, logo: &Tree, version: &str) -> Result<()> {
    const ICON_FILE: &str = "giligili.ico";
    fs::write(out_dir.join(ICON_FILE), windows_icon(logo)?).context("write Windows icon")?;

    fs::write(out_dir.join("installer-logo.png"), render_png(logo, 256)?)
        .context("write installer logo PNG")?;

    write_msix_assets(out_dir, logo)?;

    let [major, minor, patch] = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
    ]
    .map(|part| {
        part.parse::<u16>()
            .context("Windows version component must fit in 16 bits")
    });
    let (major, minor, patch) = (major?, minor?, patch?);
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
    fs::write(&rc, resource).context("write Windows resource script")?;
    embed_resource::compile_for(rc, [BINARY_NAME], embed_resource::NONE)
        .manifest_required()
        .context("embed Windows icon and version resources")
}

fn write_msix_assets(out_dir: &Path, logo: &Tree) -> Result<()> {
    const APP_LIST_ICON: &str = "msix-logo-44";
    const TARGET_SIZES: [u32; 14] = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256];

    let assets = out_dir.join("msix-assets");
    fs::create_dir_all(&assets).context("create MSIX assets directory")?;
    for (name, size) in [(APP_LIST_ICON, 44), ("msix-logo-50", 50), ("msix-logo-150", 150)] {
        for (scale, suffix) in [(1, ""), (2, ".scale-200"), (4, ".scale-400")] {
            let path = assets.join(format!("{name}{suffix}.png"));
            fs::write(&path, render_png(logo, size * scale)?)
                .with_context(|| format!("write {}", path.display()))?;
        }
    }

    for size in TARGET_SIZES {
        let png = render_shell_icon(logo, size)?;
        for suffix in ["", "_altform-unplated", "_altform-lightunplated"] {
            let path = assets.join(format!("{APP_LIST_ICON}.targetsize-{size}{suffix}.png"));
            fs::write(&path, &png).with_context(|| format!("write {}", path.display()))?;
        }
    }
    Ok(())
}
