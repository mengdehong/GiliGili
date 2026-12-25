//! Views drawn by GPUI's renderer offscreen and read back as pixels
//! (feature `shot`: GPUI's headless renderer, Metal on macOS, Direct3D 11
//! on Windows, wgpu on Linux; skipped where the machine has none), with
//! the system's real text system. A test binary of its own, run on the
//! main thread (no test harness): nsh's main-thread queue belongs to the
//! first app a process makes.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures_util::future::{Either, select};
use gpui::{AppContext as _, HeadlessAppContext, px, size};
use nsh_platform_gpui::{App, AppOptions, AppView, Bundle, Root};

/// A PNG of `w` × `h` pixels, its left half red and its right half green,
/// as a data URI.
fn halves(w: u32, h: u32) -> String {
    let image = image::RgbaImage::from_fn(w, h, |x, _| {
        if x < w / 2 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 255, 0, 255])
        }
    });
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    use base64::Engine as _;
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    )
}

/// An SVG of 40 × 20 points, its left half `fill`, its right half empty.
fn half_icon(fill: &str) -> String {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20"><rect width="20" height="20" fill="{fill}"/></svg>"#
    );
    use base64::Engine as _;
    format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    )
}

/// Turned a quarter clockwise, each picture's left half is on top:
/// a photo turned itself (resampled), a tinted icon in a turned box and a
/// one-color icon (both turned by the GPU), and a photo in a turned,
/// rounded and clipping card (resampled, cut to the card's corners).
fn app() -> String {
    format!(
        r##"
import {{ mount, Image, View }} from "nsh";

const PHOTO = "{photo}";
const ICON = "{icon}";
const RED_ICON = "{red_icon}";

function App() {{
  return (
    <View style={{{{ flex: 1, backgroundColor: "#ffffff" }}}}>
      <Image src={{PHOTO}} style={{{{ position: "absolute", left: 20, top: 30, width: 40, height: 20, transform: [{{ rotate: "90deg" }}] }}}} />
      <View style={{{{ position: "absolute", left: 100, top: 30, width: 40, height: 20, transform: [{{ rotate: "90deg" }}] }}}}>
        <Image src={{ICON}} style={{{{ width: 40, height: 20, tintColor: "#0000ff" }}}} />
      </View>
      <Image src={{RED_ICON}} style={{{{ position: "absolute", left: 180, top: 30, width: 40, height: 20, transform: [{{ rotate: "90deg" }}] }}}} />
      <View style={{{{ position: "absolute", left: 20, top: 100, width: 60, height: 60, borderRadius: 30, overflow: "hidden", transform: [{{ rotate: "90deg" }}] }}}}>
        <Image src={{PHOTO}} style={{{{ width: 60, height: 60 }}}} />
      </View>
    </View>
  );
}}
mount(App);
"##,
        photo = halves(40, 20),
        icon = half_icon("#000000"),
        red_icon = half_icon("#ff0000"),
    )
}

/// Squares 40 × 40 turned by 0°, 30° and 180° (a row each), each with a
/// "T": a text view, one underlined, one with a text shadow, and a canvas's
/// `fillText` (longbridge/nsh#3255: the glyphs stayed upright, and at 180°
/// a text view's were not drawn).
fn turned_text_app() -> String {
    r##"
import { mount, Canvas, Text, View } from "nsh";

function Box(p: { left: number; top: number; angle: number; text?: object; canvas?: boolean }) {
  return (
    <View
      style={{ position: "absolute", left: p.left, top: p.top, width: 40, height: 40, alignItems: "center", justifyContent: "center", backgroundColor: "#38bdf8", transform: `rotate(${p.angle}deg)` }}
    >
      {p.canvas ? (
        <Canvas
          style={{ width: 40, height: 40 }}
          draw={(cx) => {
            cx.fillStyle = "#000000";
            cx.font = "bold 28px sans-serif";
            cx.textAlign = "center";
            cx.textBaseline = "middle";
            cx.fillText("T", 20, 20);
          }}
        />
      ) : (
        <Text style={{ color: "#000000", fontSize: 28, fontWeight: "bold", ...p.text }}>T</Text>
      )}
    </View>
  );
}

function App() {
  return (
    <View style={{ flex: 1, backgroundColor: "#ffffff" }}>
      {[0, 30, 180].flatMap((angle, row) => [
        <Box left={10} top={10 + row * 60} angle={angle} />,
        <Box left={65} top={10 + row * 60} angle={angle} text={{ textDecorationLine: "underline" }} />,
        <Box left={120} top={10 + row * 60} angle={angle} text={{ textShadow: "3px 3px rgb(255,255,255)" }} />,
        <Box left={175} top={10 + row * 60} angle={angle} canvas />,
      ])}
    </View>
  );
}
mount(App);
"##
    .into()
}

/// Dark pixels in the top and bottom halves of the 40 × 40 square at
/// `(x, y)` (window points).
fn ink(shot: &image::RgbaImage, scale: f32, (x, y): (f32, f32)) -> (u32, u32) {
    let (x0, y0, side) = (
        (x * scale) as u32,
        (y * scale) as u32,
        (40.0 * scale) as u32,
    );
    let (mut top, mut bottom) = (0, 0);
    for py in y0..y0 + side {
        for px in x0..x0 + side {
            let p = shot.get_pixel(px, py).0;
            if u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) < 150 {
                if py < y0 + side / 2 {
                    top += 1;
                } else {
                    bottom += 1;
                }
            }
        }
    }
    (top, bottom)
}

/// Text turns with its view: a "T" upright has its ink at the top, turned
/// by 180° at the bottom, in text views and canvases alike.
fn turned_text(cx: &mut HeadlessAppContext, output: Option<&Path>) {
    let window = open(cx, &turned_text_app());
    // (left, top, upright, what).
    let squares = [
        ((10.0, 10.0), true, "an upright text view"),
        ((175.0, 10.0), true, "an upright canvas"),
        // (Not the underlined one: its underline, turned, is at the top.)
        ((10.0, 130.0), false, "a text view turned by 180°"),
        ((175.0, 130.0), false, "a canvas turned by 180°"),
    ];
    let start = Instant::now();
    loop {
        draw(cx, window);
        let shot = cx.capture_screenshot(window.into()).unwrap();
        let scale = shot.width() as f32 / 240.0;
        let min = (20.0 * scale * scale) as u32;
        let wrong: Vec<String> = squares
            .iter()
            .filter_map(|&(at, upright, what)| {
                let (top, bottom) = ink(&shot, scale, at);
                let (head, foot) = if upright {
                    (top, bottom)
                } else {
                    (bottom, top)
                };
                // The bar of a "T" has more ink than its stem.
                (head < min || 2 * head < 3 * foot).then(|| {
                    format!("{what}: {top} dark pixels in the top half, {bottom} in the bottom")
                })
            })
            .collect();
        // The system's fonts (the glyphs' outlines) are found by a worker.
        if wrong.is_empty() || start.elapsed() > Duration::from_secs(15) {
            if let Some(output) = output {
                let path = output.join("turned-text.png");
                shot.save(&path).unwrap();
                println!("render: turned text screenshot: {}", path.display());
            }
            assert!(wrong.is_empty(), "{}", wrong.join("; "));
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Words with a red dashed underline 2 points thick: (top, font size,
/// word). Their lines are 32 to 87 points long, CJK and Latin, one of them
/// in two fonts.
const DASHED: &[(f32, f32, &str)] = &[
    (10.0, 16.0, "纳指"),
    (40.0, 16.0, "欧洲央行"),
    (70.0, 18.0, "欧洲央行"),
    (100.0, 18.0, "标普 500"),
    (130.0, 16.0, "Nasdaq 100"),
];

fn dashed_app() -> String {
    let words: Vec<String> = DASHED
        .iter()
        .map(|(top, size, word)| format!("[{top}, {size}, {word:?}]"))
        .collect();
    r##"
import { mount, Text, View } from "nsh";

const WORDS: [number, number, string][] = [__WORDS__];

function App() {
  return (
    <View style={{ flex: 1, backgroundColor: "#ffffff" }}>
      {WORDS.map(([top, size, word]) => (
        <Text style={{ position: "absolute", left: 20, top, color: "#000000", fontSize: size, lineHeight: 28, textDecorationLine: "underline", textDecorationStyle: "dashed", textDecorationColor: "#ff0000", textDecorationThickness: 2, textUnderlineOffset: 4 }}>{word}</Text>
      ))}
    </View>
  );
}
mount(App);
"##
    .replace("__WORDS__", &words.join(", "))
}

/// The red runs along the band of window points `top..top + 28`, as
/// (start, length) in points: per column of pixels the strongest red over
/// white (`r - g`, an alpha), summed over each run of columns.
fn red_runs(shot: &image::RgbaImage, scale: f32, top: f32) -> Vec<(f32, f32)> {
    let (y0, y1) = (
        (top * scale) as u32,
        (((top + 28.0) * scale) as u32).min(shot.height()),
    );
    let mut runs = Vec::new();
    let mut run: Option<(u32, f32)> = None;
    for x in 0..shot.width() {
        let red = (y0..y1)
            .map(|y| {
                let p = shot.get_pixel(x, y).0;
                (f32::from(p[0]) - f32::from(p[1])).max(0.0) / 255.0
            })
            .fold(0.0, f32::max);
        if red > 0.04 {
            run = Some(run.map_or((x, red), |(start, sum)| (start, sum + red)));
        } else if let Some((start, sum)) = run.take() {
            runs.push((start as f32 / scale, sum / scale));
        }
    }
    runs.extend(run.map(|(start, sum)| (start as f32 / scale, sum / scale)));
    runs
}

/// A dashed line starts and ends with a whole dash, its gaps evened out
/// over its length: its last dash was cut short where the length ran out
/// (1.5 points of a 6-point dash under 欧洲央行 at 18 points).
fn dashed_ends(cx: &mut HeadlessAppContext, output: Option<&Path>) {
    let window = open(cx, &dashed_app());
    let start = Instant::now();
    loop {
        draw(cx, window);
        let shot = cx.capture_screenshot(window.into()).unwrap();
        let scale = shot.width() as f32 / 240.0;
        let pixel = 1.0 / scale;
        let wrong: Vec<String> = DASHED
            .iter()
            .filter_map(|&(top, size, word)| {
                let dashes = red_runs(&shot, scale, top);
                let gaps: Vec<f32> = dashes
                    .windows(2)
                    .map(|d| d[1].0 - d[0].0 - d[0].1)
                    .collect();
                let even = gaps.iter().fold(f32::MIN, |a, &b| a.max(b))
                    - gaps.iter().fold(f32::MAX, |a, &b| a.min(b))
                    <= pixel + 0.01;
                let whole = dashes.iter().all(|d| (d.1 - 6.0).abs() <= pixel / 2.0);
                (dashes.len() < 2 || !whole || !even).then(|| {
                    format!("{word:?} at {size} points: dashes (start, length) {dashes:?}")
                })
            })
            .collect();
        // The system's fonts are found by a worker.
        if wrong.is_empty() || start.elapsed() > Duration::from_secs(15) {
            if let Some(output) = output {
                let path = output.join("dashed-ends.png");
                shot.save(&path).unwrap();
                println!("render: dashed lines screenshot: {}", path.display());
            }
            assert!(wrong.is_empty(), "{}", wrong.join("; "));
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Blue text after a red zero-width character, a line each.
const ZERO_WIDTH_APP: &str = r##"
import { mount, Text, View } from "nsh";

function App() {
  return (
    <View style={{ flex: 1, padding: 10, gap: 10, backgroundColor: "#ffffff" }}>
      {["\u200b", "\u2060"].map((mark) => (
        <Text style={{ color: "#ff0000", fontSize: 32, fontWeight: "bold" }}>
          {mark}
          <Text style={{ color: "#0000ff" }}>HHH</Text>
        </Text>
      ))}
    </View>
  );
}
mount(App);
"##;

/// A character that draws nothing leaves the text after it its own color.
fn zero_width_spans(cx: &mut HeadlessAppContext, output: Option<&Path>) {
    let window = open(cx, ZERO_WIDTH_APP);
    let start = Instant::now();
    loop {
        draw(cx, window);
        let shot = cx.capture_screenshot(window.into()).unwrap();
        let scale = shot.width() as f32 / 240.0;
        let of = |color| {
            shot.pixels()
                .filter(|p| near([p.0[0], p.0[1], p.0[2]], color))
                .count()
        };
        let (red, blue) = (of(RED), of(BLUE));
        let drawn = blue + red > (400.0 * scale * scale) as usize;
        if drawn && red == 0 {
            return;
        }
        if start.elapsed() > Duration::from_secs(15) {
            if let Some(output) = output {
                shot.save(output.join("zero-width-spans.png")).unwrap();
            }
            panic!("{blue} blue pixels and {red} red ones, not only blue");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The pixel at window point `(x, y)` of a screenshot `scale` pixels a
/// point.
fn pixel(shot: &image::RgbaImage, scale: f32, (x, y): (f32, f32)) -> [u8; 3] {
    let p = shot.get_pixel((x * scale) as u32, (y * scale) as u32).0;
    [p[0], p[1], p[2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 24)
}

const WHITE: [u8; 3] = [255, 255, 255];
const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

/// What each point should show: (point, color, what it shows).
const EXPECTED: &[((f32, f32), [u8; 3], &str)] = &[
    // The photo (center 40, 40): 20 wide, 40 tall.
    (
        (40.0, 25.0),
        RED,
        "the photo's left half, turned to the top",
    ),
    (
        (40.0, 55.0),
        GREEN,
        "the photo's right half, turned to the bottom",
    ),
    (
        (25.0, 40.0),
        WHITE,
        "left of the turned photo (its upright left half)",
    ),
    // The tinted icon (center 120, 40).
    (
        (120.0, 25.0),
        BLUE,
        "the tinted icon's half, turned to the top",
    ),
    ((120.0, 55.0), WHITE, "the tinted icon's empty half"),
    ((105.0, 40.0), WHITE, "left of the turned tinted icon"),
    // The one-color icon (center 200, 40).
    ((200.0, 25.0), RED, "the red icon's half, turned to the top"),
    ((185.0, 40.0), WHITE, "left of the turned red icon"),
    // The round card (center 50, 130, radius 30).
    (
        (50.0, 110.0),
        RED,
        "the card's photo, its left half turned to the top",
    ),
    (
        (50.0, 150.0),
        GREEN,
        "the card's photo, its right half at the bottom",
    ),
    ((23.0, 103.0), WHITE, "outside the card's round corner"),
];

/// Rings and solid shadows (no blur) on white. An outer shadow is cut
/// out of its view, as CSS cuts it out of the border box: a view with no
/// background, or a translucent one, does not show it. Top row: a ring
/// around a view with no background, and a solid shadow moved by 10.25
/// each way (its edges under the view cross the centers of pixels, where a
/// sliver of them would show); bottom row: rings around an opaque view, a
/// half-transparent one, and a view turned by 45°.
const SOLID_SHADOWS_APP: &str = r##"
import { mount, View } from "nsh";

function App() {
  return (
    <View style={{ flex: 1, backgroundColor: "#ffffff" }}>
      <View class="ring-6 ring-[#ff0000]" style={{ position: "absolute", left: 20, top: 20, width: 60, height: 40, borderRadius: 8 }} />
      <View style={{ position: "absolute", left: 100, top: 20, width: 60, height: 40, boxShadow: "10.25px 10.25px 0 0 #ff0000" }} />
      <View style={{ position: "absolute", left: 20, top: 100, width: 60, height: 40, backgroundColor: "#0000ff", boxShadow: "0 0 0 6px #ff0000" }} />
      <View style={{ position: "absolute", left: 100, top: 100, width: 60, height: 40, backgroundColor: "#0000ff80", boxShadow: "0 0 0 6px #ff0000" }} />
      <View style={{ position: "absolute", left: 190, top: 105, width: 30, height: 30, boxShadow: "0 0 0 6px #ff0000", transform: [{ rotate: "45deg" }] }} />
    </View>
  );
}
mount(App);
"##;

/// Half-transparent blue over white.
const LIGHT_BLUE: [u8; 3] = [127, 127, 255];

const SOLID_SHADOWS: &[((f32, f32), [u8; 3], &str)] = &[
    (
        (50.0, 40.0),
        WHITE,
        "inside a ringed view with no background",
    ),
    ((50.0, 23.0), WHITE, "just inside that view's top edge"),
    ((50.0, 17.0), RED, "the ring above that view"),
    (
        (135.0, 45.0),
        WHITE,
        "where a view with no background covers its moved shadow",
    ),
    (
        (110.25, 30.0),
        WHITE,
        "the moved shadow's edge under the view",
    ),
    (
        (165.0, 65.0),
        RED,
        "the moved shadow past the view's corner",
    ),
    ((50.0, 120.0), BLUE, "a ringed view's opaque background"),
    ((50.0, 97.0), RED, "the ring above the opaque view"),
    (
        (130.0, 120.0),
        LIGHT_BLUE,
        "a ringed view's half-transparent background over white",
    ),
    (
        (130.0, 97.0),
        RED,
        "the ring above the half-transparent view",
    ),
    ((205.0, 120.0), WHITE, "inside a turned ringed view"),
    (
        (205.0, 94.5),
        RED,
        "the ring at the turned view's top corner",
    ),
];

/// A scroll view 200 × 160 at (20, 10) over 200 × 160 of content, the
/// photo 100 × 80 at its top left, zoomed to 2× around its middle: the
/// viewport shows the content from (50, 40), the photo's right half at
/// twice its size in its top left quarter. `text` adds 60 lines of text
/// under the photo, `steps` zooms by another step every 16 ms.
fn zoom_app(text: bool, steps: bool) -> String {
    let lines = if text {
        r#"<Each of={LINES}>{(i) => <Text style={{ fontSize: 9 }}>Line {i} of zoomed text</Text>}</Each>"#
    } else {
        ""
    };
    let steps = if steps {
        r#"let i = 0;
setInterval(() => {
  i += 1;
  scroll.zoomTo({ scale: 1 + (i % 60) / 20, animated: false });
}, 16);"#
    } else {
        ""
    };
    format!(
        r##"
import {{ mount, Image, Scroll, type ScrollRef, Text, View }} from "nsh";

const PHOTO = "{photo}";
const LINES = Array.from({{ length: 60 }}, (_, i) => i);
let scroll!: ScrollRef;

function App() {{
  return (
    <View style={{{{ flex: 1, backgroundColor: "#ffffff" }}}}>
      <Scroll ref={{scroll}} maximumZoomScale={{4}} zoomScale={{2}} style={{{{ position: "absolute", left: 20, top: 10, width: 200, height: 160 }}}}>
        <View style={{{{ width: 200, height: 160 }}}}>
          <Image src={{PHOTO}} style={{{{ width: 100, height: 80 }}}} />
          {lines}
        </View>
      </Scroll>
    </View>
  );
}}
mount(App);
{steps}
"##,
        photo = halves(100, 80),
    )
}

/// What the zoomed scroll view shows (window points).
const ZOOMED: &[((f32, f32), [u8; 3], &str)] = &[
    (
        (25.0, 15.0),
        GREEN,
        "the photo's right half at the viewport's top left (red unzoomed)",
    ),
    (
        (60.0, 40.0),
        GREEN,
        "content (70, 55), the photo's right half (red unzoomed)",
    ),
    ((115.0, 85.0), GREEN, "near the photo's zoomed bottom right"),
    ((125.0, 40.0), WHITE, "right of the zoomed photo"),
    ((60.0, 100.0), WHITE, "below the zoomed photo"),
    ((230.0, 100.0), WHITE, "outside the scroll view"),
];

fn main() {
    if !cfg!(feature = "js") {
        eprintln!("no JS engine here: skipped");
        return;
    }
    let probe = gpui_platform::current_headless_renderer();
    if !matches!(probe, Ok(Some(_))) {
        eprintln!("no headless renderer here: skipped");
        return;
    }
    drop(probe);
    // Not a headless platform's text system: on Windows it shapes no text.
    let text = gpui_platform::current_text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    // The engine and the image decoders run on threads of their own.
    cx.allow_parking();
    let output = std::env::var_os("NSH_RENDER_OUTPUT_DIR").map(PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    if cfg!(feature = "svg") {
        shows(
            &mut cx,
            &app(),
            EXPECTED,
            "turned-images",
            output.as_deref(),
        );
        println!("render: turned images and icons turn with their views: ok");
    }
    turned_text(&mut cx, output.as_deref());
    println!("render: text turns with its view: ok");
    dashed_ends(&mut cx, output.as_deref());
    println!("render: dashed lines start and end with whole dashes: ok");
    zero_width_spans(&mut cx, output.as_deref());
    println!("render: text after a zero-width character keeps its color: ok");
    shows(
        &mut cx,
        SOLID_SHADOWS_APP,
        SOLID_SHADOWS,
        "solid-shadows",
        output.as_deref(),
    );
    println!("render: rings and solid shadows stay outside their views: ok");
    shows(
        &mut cx,
        &zoom_app(false, false),
        ZOOMED,
        "zoomed-scroll",
        output.as_deref(),
    );
    println!("render: zoomed scroll views draw their content scaled: ok");
    if let Some(output) = &output {
        embedding_screenshots(&mut cx, output);
    }
    if std::env::var_os("NSH_RENDER_BENCH").is_some() {
        zoom_frames(&mut cx);
        long_input_frames(&mut cx);
    }
}

/// Render fixtures neither read nor write the host's persisted state.
struct RenderStorage;

impl nsh_engine::StorageBackend for RenderStorage {
    fn load(&self) -> Result<BTreeMap<String, String>, String> {
        Ok(BTreeMap::new())
    }

    fn write(&self, _: nsh_engine::StorageChange) -> Result<(), String> {
        Err("render fixtures do not persist storage".into())
    }
}

fn render_options() -> AppOptions {
    AppOptions {
        cache: nsh_engine::CacheOptions::off(),
        storage: Some(Arc::new(RenderStorage)),
        data_dir: Some(std::env::temp_dir().join(format!("nsh-render-{}", std::process::id()))),
        ..Default::default()
    }
}

#[expect(missing_docs)]
pub mod giligili {
    include!(concat!(env!("ROOT"), "/ui/nsh/widgets/src/related.rs"));
}

#[expect(missing_docs)]
pub mod media_rail {
    include!(concat!(env!("ROOT"), "/ui/nsh/widgets/src/media_rail.rs"));
}

pub use media_rail::MediaRail;

#[expect(missing_docs)]
pub mod tile {
    include!(concat!(env!("ROOT"), "/ui/nsh/widgets/src/tile.rs"));
}

#[expect(missing_docs)]
pub mod finished {
    include!(concat!(env!("ROOT"), "/ui/nsh/widgets/src/finished.rs"));
}

struct Sample(&'static str);

struct LaidOut(Mutex<Option<futures_channel::oneshot::Sender<()>>>);

/// Ordinary NSH text inherits the host's foreground; the last line opts out.
#[nsh_core::element::component]
fn EmbeddedTheme() -> impl nsh_core::element::IntoElement {
    use nsh_core::prelude::*;

    let ready = nsh_core::element::engine_context::<LaidOut>().unwrap();
    let sample = engine_context::<Sample>().unwrap();
    let style = giligili::RelatedStyle::desktop(0xedf2f7, 0x99aabb, 1.);
    let content = if sample.0 == "related" {
        let cover = || view().w(px(96.)).h(px(54.)).flex_none().bg(rgb(0x335577));
        view()
            .size_full()
            .gap(px(7.))
            .child(style.row(cover(), "短标题", "作者"))
            .child(style.row(
                cover(),
                "混排 GPUI 123 与足够长的标题，换行并验证省略号。".repeat(3),
                "作者",
            ))
    } else if sample.0 == "season" {
        let cover = || view().w(px(48.)).h(px(64.)).flex_none().bg(rgb(0x335577));
        view()
            .size_full()
            .gap(px(7.))
            .child(style.row_with_details(
                cover(),
                "竖版封面与评分",
                Some("全 12 集"),
                Some(text("9.2 分 · 8.8 万追看").text_size(px(12.)).text_color(rgb(0xffcc33))),
            ))
            .child(style.row_with_details(cover(), "没有副标题", None::<String>, None::<View>))
    } else if sample.0 == "home" {
        let metrics = || tile::TitleMetrics {
            size: 15.,
            line_height: 22.,
            single_line: false,
        };
        let meta = tile::tile_metadata(px(6.), px(28.), px(0.))
            .child(
                tile::tile_owner("首页作者", || 1., false, rgb(0x1f2937))
                    .flex_1()
                    .min_w_0(),
            )
            .child(view().w(px(12.)).h(px(12.)).bg(rgb(0x33aaff)));
        view().size_full().bg(rgb(0xf8fafc)).child(
            tile::video_tile()
                .gap(px(6.))
                .child(view().w_full().h(px(96.)).bg(rgb(0x335577)))
                .child(tile::tile_caption(
                    "首页推荐视频与足够长的标题，换行并验证省略号。".repeat(2),
                    metrics,
                    FontWeight(600),
                    rgb(0x0f172a),
                    meta,
                ))
                .w(px(200.)),
        )
    } else if matches!(sample.0, "rail" | "rail-compact") {
        let card = tile::RailStyle {
            title_size: 12.25,
            title_lines: if sample.0 == "rail-compact" { 2 } else { 1 },
            title_weight: Some(500),
            subtitle_size: 10.5,
            gap: 3.5,
        };
        let cover = || view().w_full().h(px(90.)).bg(rgb(0x335577));
        let colors = [rgb(0x14233a), rgb(0x008351)];
        view()
            .size_full()
            .flex_row()
            .gap(px(12.))
            .child(
                card.tile(
                    cover(),
                    "横向卡片只显示一行标题，后续内容需要省略".repeat(3),
                    "作者和进度".repeat(6),
                    colors,
                    Some(view().w(px(12.)).h(px(12.)).bg(rgb(0xee9900))),
                )
                .w(px(168.)),
            )
            .child(card.tile(cover(), "短标题", "", colors, None::<View>).w(px(168.)))
    } else if sample.0 == "finished" {
        let panel = finished::FinishedPanel::desktop(finished::FinishedMetrics {
            sidebar_inset: 0.,
            card_width: 206.,
            cover_height: 110.,
            gap: 12.,
            padding: [7., 3.5],
            menu: 20.,
            header_size: 12.25,
            title_size: 12.25,
            title_height: 34.,
            title_line: 17.,
            meta_size: 10.5,
            meta_line: 16.,
        });
        view().size_full().child(panel.card(
            0,
            "播放结束，片尾推荐与两行标题的换行测试",
            "作者 · 5.6万",
            view().bg(rgb(0x335577)),
            None::<View>,
        ))
    } else {
        view()
            .size_full()
            .p(Points(20.0))
            .gap(Points(12.0))
            .child(
                svg(nsh_core::element::ImageSrc::svg_markup(include_str!(concat!(
                    env!("ROOT"), "/assets/icons/iconoir/plus.svg"
                ))))
                .absolute()
                .top(px(8.))
                .right(px(8.))
                .size(px(48.))
                .text_color(rgb(0xe23675)),
            )
            .child(
                svg(nsh_core::element::ImageSrc::svg_markup(include_str!(concat!(
                    env!("ROOT"), "/assets/icons/custom/more.svg"
                ))))
                .absolute()
                .top(px(20.))
                .right(px(60.))
                .size(px(24.))
                .text_color(rgb(0x2099cd)),
            )
            .child(
                text("Embedded section")
                    .text_size(Points(20.0))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(text("Text follows the host theme."))
            .child(
                text("An explicit muted color stays muted.")
                    .text_sm()
                    .text_color(rgb(0x778899)),
            )
    };
    content.on_layout(move |_: &Bounds<Points>| {
        if let Some(ready) = ready.0.lock().unwrap().take() {
            drop(nsh_core::element::run_on_main_thread(move || {
                let _ = ready.send(());
            }));
        }
    })
}

/// Save actual NSH embeddings in both host appearances.
fn embedding_screenshots(cx: &mut HeadlessAppContext, output: &Path) {
    use nsh_core::platform::Appearance;

    let theme = r##"{ "cssVars": {
        "light": { "background": "#f8fafc", "foreground": "#172033" },
        "dark": { "background": "#141821", "foreground": "#edf2f7" }
    } }"##;
    for (name, appearance) in [
        ("light", Appearance::Light),
        ("dark", Appearance::Dark),
        ("related", Appearance::Dark),
        ("season", Appearance::Dark),
        ("finished", Appearance::Dark),
        ("home", Appearance::Light),
        ("rail", Appearance::Light),
        ("rail-compact", Appearance::Light),
    ] {
        let (tx, rx) = futures_channel::oneshot::channel();
        let context = nsh_engine::EngineContext::default()
            .with(LaidOut(Mutex::new(Some(tx))))
            .with(Sample(name));
        let options = AppOptions { context, ..render_options() };
        let window = cx
            .open_window(size(px(360.0), px(180.0)), |window, cx| {
                cx.new(|cx| AppView::new(options, window, cx))
            })
            .unwrap();
        // Give the engine the host's viewport before loading the content.
        draw(cx, window);
        cx.update(|cx| {
            window
                .update(cx, |view, _, cx| {
                    view.set_theme_json(theme, cx).unwrap();
                    view.set_appearance(appearance, cx);
                    view.load(App::Rust(Root::of::<EmbeddedTheme>()));
                })
                .unwrap();
        });
        // Readiness comes only from layout; this timer just guards against a hang.
        let deadline = cx.background_executor().timer(Duration::from_secs(10));
        cx.foreground_executor().block_test(async {
            match select(rx, deadline).await {
                Either::Left((ready, _)) => ready.expect("layout acknowledgement dropped"),
                Either::Right(_) => panic!("timed out waiting for {name} embedding layout"),
            }
        });
        draw(cx, window);
        let path = output.join(format!("embedding-{name}.png"));
        let shot = cx.capture_screenshot(window.into()).unwrap();
        let scale = shot.width() as f32 / 360.;
        if matches!(name, "light" | "dark") && cfg!(feature = "svg") {
            for position in [(328., 26.), (334., 32.)] {
                assert!(near(pixel(&shot, scale, position), [0xe2, 0x36, 0x75]));
            }
            assert!(!near(pixel(&shot, scale, (334., 26.)), [0xe2, 0x36, 0x75]));
            for x in [280., 288., 296.] {
                assert!(near(pixel(&shot, scale, (x, 32.)), [0x20, 0x99, 0xcd]));
            }
        } else if name == "season" {
            for y in [32., 120.] {
                assert!(near(pixel(&shot, scale, (25., y)), [0x33, 0x55, 0x77]));
            }
            assert!(
                shot.enumerate_pixels().any(|(x, _, p)| {
                    x as f32 > 60. * scale && p[0] > 190 && p[1] > 130 && p[2] < 100
                })
            );
        } else if name == "home" {
            assert!(near(pixel(&shot, scale, (100., 55.)), [0x33, 0x55, 0x77]));
            assert!(near(pixel(&shot, scale, (194., 160.)), [0x33, 0xaa, 0xff]));
            for (top, bottom) in [(102., 124.), (124., 146.), (146., 174.)] {
                assert!(shot.enumerate_pixels().any(|(x, y, p)| {
                    (x as f32) < 180. * scale
                        && (top * scale..bottom * scale).contains(&(y as f32))
                        && p[0] < 100
                }));
            }
        } else if matches!(name, "rail" | "rail-compact") {
            let compact = name == "rail-compact";
            for x in [80., 260.] {
                assert!(near(pixel(&shot, scale, (x, 45.)), [0x33, 0x55, 0x77]));
            }
            let mut titles = [false; 2];
            let mut second_line = false;
            let mut subtitle = false;
            let mut trailing = false;
            for (x, y, p) in shot.enumerate_pixels() {
                let x = x as f32 / scale;
                let y = y as f32 / scale;
                if y < 90. { continue; }
                if p[0] < 80 && p[1] < 85 && p[2] < 100 {
                    assert!(y >= 92. && y < if compact && x < 168. { 130. } else { 112. });
                    second_line |= y >= 112.;
                    assert!(x < 168. || (180.0..348.0).contains(&x));
                    titles[usize::from(x >= 180.)] = true;
                }
                if p[0] < 80 && p[1] > 100 && p[1] > p[2] {
                    assert!(x < 154. && y > if compact { 124. } else { 108. });
                    subtitle = true;
                }
                if near([p[0], p[1], p[2]], [0xee, 0x99, 0]) {
                    assert!((155.0..169.0).contains(&x) && y > if compact { 124. } else { 108. });
                    trailing = true;
                }
            }
            assert!(titles == [true; 2] && second_line == compact && subtitle && trailing);
        } else if name == "finished" {
            assert!(near(pixel(&shot, scale, (100., 55.)), [0x33, 0x55, 0x77]));
            for (top, bottom) in [(114., 130.), (131., 147.), (148., 164.)] {
                assert!(shot.enumerate_pixels().any(|(_, y, p)| {
                    (top * scale..bottom * scale).contains(&(y as f32)) && p[0] > 125
                }));
            }
        } else if name == "related" {
            for y in [30., 99.] {
                assert!(near(pixel(&shot, scale, (52., y)), [0x33, 0x55, 0x77]));
            }
            assert!(
                shot.enumerate_pixels()
                    .any(|(x, _, p)| x as f32 > 112. * scale && p[0] > 180)
            );
        }
        shot.save(&path).unwrap();
        println!("render: embedding screenshot: {}", path.display());
        cx.update(|cx| window.update(cx, |view, _, _| view.stop()).unwrap());
    }
}

/// Opens a 240 × 180 window running `code`.
fn open(cx: &mut HeadlessAppContext, code: &str) -> gpui::WindowHandle<AppView> {
    let options = AppOptions {
        inline_root: true,
        ..render_options()
    };
    let window = cx
        .open_window(size(px(240.0), px(180.0)), |window, cx| {
            cx.new(|cx| AppView::new(options, window, cx))
        })
        .unwrap();
    let code = nsh_bundler::compile_module("App.tsx", code, &[]).unwrap();
    cx.update(|cx| {
        window
            .update(cx, |view, _, _| view.load(App::Js(Bundle::source(code))))
            .unwrap()
    });
    window
}

/// Draws a frame of `window`; how long drawing took.
fn draw(cx: &mut HeadlessAppContext, window: gpui::WindowHandle<AppView>) -> Duration {
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        let start = Instant::now();
        window.draw(cx).clear(cx);
        start.elapsed()
    })
    .unwrap()
}

/// Runs `code` until a frame shows what `expected` says. Saves the last
/// screenshot on failure only when an output directory was requested.
fn shows(
    cx: &mut HeadlessAppContext,
    code: &str,
    expected: &[((f32, f32), [u8; 3], &str)],
    name: &str,
    output: Option<&Path>,
) {
    let window = open(cx, code);
    let start = Instant::now();
    loop {
        draw(cx, window);
        let shot = cx.capture_screenshot(window.into()).unwrap();
        let scale = shot.width() as f32 / 240.0;
        let wrong: Vec<String> = expected
            .iter()
            .filter_map(|&(at, want, what)| {
                let got = pixel(&shot, scale, at);
                (!near(got, want)).then(|| format!("{what} at {at:?}: {got:?}, not {want:?}"))
            })
            .collect();
        if wrong.is_empty() {
            return;
        }
        if start.elapsed() > Duration::from_secs(15) {
            if let Some(output) = output {
                let path = output.join(format!("nsh-{name}.png"));
                shot.save(&path).unwrap();
                panic!("{} (screenshot: {})", wrong.join("; "), path.display());
            }
            panic!("{}", wrong.join("; "));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What drawing costs while the zoom changes every 16 ms (a new scale,
/// so new glyph sizes, nearly every frame), against the same content at
/// rest: `NSH_RENDER_BENCH=1`.
fn zoom_frames(cx: &mut HeadlessAppContext) {
    for (steps, what) in [(false, "at rest, 2x"), (true, "zooming")] {
        let window = open(cx, &zoom_app(true, steps));
        let warm = Instant::now();
        while warm.elapsed() < Duration::from_secs(2) {
            draw(cx, window);
            std::thread::sleep(Duration::from_millis(8));
        }
        let mut times = Vec::new();
        let mut changed = 0;
        let mut last = cx.capture_screenshot(window.into()).unwrap();
        while times.len() < 240 {
            times.push(draw(cx, window).as_secs_f64() * 1e3);
            if times.len() % 20 == 0 {
                let shot = cx.capture_screenshot(window.into()).unwrap();
                changed += usize::from(shot != last);
                last = shot;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "render: {what}: mean {mean:.2} ms, median {:.2} ms, p95 {:.2} ms, max {:.2} ms a frame ({changed} of 12 samples changed)",
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times[times.len() - 1],
        );
    }
}

/// A single-line field holding 10,240 characters, a character added every
/// 16 ms (as typing it does), or at rest.
fn long_input_app(typing: bool) -> String {
    format!(
        r##"
import {{ mount, signal, View }} from "nsh";
import {{ Input }} from "nsh/base";

function App() {{
  const value = signal("abcd".repeat(2560));
  if ({typing}) setInterval(() => value.set(value() + "e"), 16);
  return (
    <View style={{{{ flex: 1, padding: 8 }}}}>
      <Input autoFocus value={{value()}} style={{{{ height: 30 }}}} />
    </View>
  );
}}
mount(App);
"##
    )
}

/// What drawing a frame of a long single-line field costs, at rest and
/// while it grows: `NSH_RENDER_BENCH=1`.
fn long_input_frames(cx: &mut HeadlessAppContext) {
    for (typing, what) in [(false, "long input at rest"), (true, "long input typing")] {
        let window = open(cx, &long_input_app(typing));
        let warm = Instant::now();
        while warm.elapsed() < Duration::from_secs(2) {
            draw(cx, window);
            std::thread::sleep(Duration::from_millis(8));
        }
        let mut times = Vec::new();
        while times.len() < 120 {
            times.push(draw(cx, window).as_secs_f64() * 1e3);
            std::thread::sleep(Duration::from_millis(16));
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "render: {what}: mean {mean:.2} ms, median {:.2} ms, p95 {:.2} ms, max {:.2} ms a frame",
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times[times.len() - 1],
        );
    }
}
