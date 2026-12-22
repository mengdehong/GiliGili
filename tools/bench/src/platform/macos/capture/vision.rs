use super::{ax::sleep, super::windows::screen_capture_access};
use block2::RcBlock;
use objc2::AnyThread;
use objc2_core_foundation::{CGRect, CGPoint, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImage};
use objc2_foundation::{NSArray, NSDictionary, NSError, ns_string};
use objc2_screen_capture_kit::{
    SCShareableContent, SCContentFilter, SCStreamConfiguration, SCScreenshotManager,
};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};
use std::{sync::mpsc, time::Duration};

pub fn missing_dimensions() -> anyhow::Error {
    if !objc2::available!(macos = 14.0) {
        anyhow::anyhow!("无法读取解码分辨率，屏幕文字识别需要 macOS 14 或更高版本")
    } else if !screen_capture_access() {
        anyhow::anyhow!("无法从辅助功能读取解码分辨率，备用文字识别需要屏幕录制权限")
    } else {
        anyhow::anyhow!("无法读取实际解码分辨率")
    }
}

pub type Rows = Vec<(CGRect, String)>;

fn capture_scale(width: f64, small: bool, native: f64) -> f64 {
    if small { 320.0 / width } else { native }
}

fn snapshot<T: Send + 'static>(
    pid: i32,
    id: u32,
    small: bool,
    process: fn(&CGImage) -> Option<T>,
) -> Option<T> {
    if !screen_capture_access() || !objc2::available!(macos = 14.0) {
        return None;
    }
    let (sender, receiver) = mpsc::channel();
    let callback = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| unsafe {
        let Some(content) = content.as_ref() else {
            let _ = sender.send(None);
            return;
        };
        let Some(window) = content.windows().iter().find(|w| {
            w.windowID() == id && w.owningApplication().is_some_and(|app| app.processID() == pid)
        }) else {
            let _ = sender.send(None);
            return;
        };
        let size = window.frame().size;
        let filter =
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window);
        let config = SCStreamConfiguration::new();
        let scale = capture_scale(size.width, small, f64::from(filter.pointPixelScale()));
        config.setWidth((size.width * scale) as usize);
        config.setHeight((size.height * scale) as usize);
        config.setShowsCursor(false);
        config.setIgnoreShadowsSingleWindow(true);
        let tx = sender.clone();
        let done = RcBlock::new(move |image: *mut CGImage, _: *mut NSError| {
            let _ = tx.send(image.as_ref().and_then(process));
        });
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&done),
        );
    });
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true,true,&callback)
    };
    receiver.recv_timeout(Duration::from_secs(3)).ok().flatten()
}

fn recognize<const CLOCK: bool>(image: &CGImage) -> Option<Rows> {
    let request = VNRecognizeTextRequest::new();
    request.setUsesLanguageCorrection(false);
    if CLOCK {
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Fast);
        request.setRecognitionLanguages(&NSArray::from_slice(&[ns_string!("en-US")]));
        unsafe {
            request.setRegionOfInterest(CGRect::new(CGPoint::new(0., 0.02), CGSize::new(0.75, 0.68)))
        };
    } else {
        request.setRecognitionLanguages(&NSArray::from_slice(&[
            ns_string!("zh-Hans"),
            ns_string!("en-US"),
        ]));
    }
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &NSDictionary::new(),
        )
    };
    handler
        .performRequests_error(&NSArray::<VNRequest>::from_slice(&[&request]))
        .ok()?;
    Some(
        request
            .results()?
            .iter()
            .filter_map(|obs| {
                let text = obs.topCandidates(1).firstObject()?.string();
                Some((unsafe { obs.boundingBox() }, text.to_string()))
            })
            .collect(),
    )
}

pub fn rows(pid: i32, id: u32, clock: bool) -> Rows {
    snapshot(
        pid,
        id,
        false,
        if clock {
            recognize::<true>
        } else {
            recognize::<false>
        },
    )
    .unwrap_or_default()
}

fn thumbnail(image: &CGImage) -> Option<[u8; 48 * 32]> {
    let w = CGImage::width(Some(image));
    let h = CGImage::height(Some(image));
    let crop = CGRect::new(
        CGPoint::new((w * 24 / 100) as f64, (h * 24 / 100) as f64),
        CGSize::new((w * 31 / 100) as f64, (h * 24 / 100) as f64),
    );
    let video = CGImage::with_image_in_rect(Some(image), crop)?;
    let mut pixels = [0u8; 48 * 32];
    let gray = CGColorSpace::new_device_gray()?;
    let ctx =
        unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), 48, 32, 8, 48, Some(&gray), 0) }?;
    CGContext::draw_image(
        Some(&ctx),
        CGRect::new(CGPoint::default(), CGSize::new(48., 32.)),
        Some(&video),
    );
    drop(ctx);
    Some(pixels)
}

pub fn moving(pid: i32, id: u32) -> bool {
    let Some(mut previous) = snapshot(pid, id, true, thumbnail) else {
        return false;
    };
    let mut changes = 0;
    for _ in 0..3 {
        sleep(230);
        let Some(pixels) = snapshot(pid, id, true, thumbnail) else {
            return false;
        };
        let different = previous
            .iter()
            .zip(pixels.iter())
            .filter(|(a, b)| a.abs_diff(**b) > 10)
            .count();
        if different * 10 > pixels.len() {
            changes += 1
        }
        previous = pixels;
    }
    changes >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_preserves_native_pixels_and_motion_uses_thumbnails() {
        for scale in [1., 2.] {
            assert_eq!(capture_scale(1280., false, scale), scale);
            assert_eq!(capture_scale(1280., true, scale), 0.25);
        }
    }
}
