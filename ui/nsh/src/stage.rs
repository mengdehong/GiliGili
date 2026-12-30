use nsh_core::{element::NativeView, prelude::*};
use serde_json::Value;

pub const VIDEO_COMPONENT: &str = "giligili.video";

pub struct MediaStage {
    inner: NativeView,
}

impl MediaStage {
    pub fn new(test_id: &str) -> Self {
        Self {
            inner: native(VIDEO_COMPONENT).test_id(test_id),
        }
    }

    pub fn handle(mut self, handle: &ElementRef) -> Self {
        self.inner = self.inner.element_ref(handle);
        self
    }

    pub fn source(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("source", value);
        self
    }

    pub fn prepare_surface(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("prepareSurface", value);
        self
    }

    pub fn volume(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("volume", value);
        self
    }

    pub fn audio_delay_ms(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("audioDelayMs", value);
        self
    }

    pub fn window_brightness(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("windowBrightness", value);
        self
    }

    pub fn picture_fit(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("pictureFit", value);
        self
    }

    pub fn picture_transform(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("pictureTransform", value);
        self
    }

    pub fn overlay(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("overlay", value);
        self
    }

    pub fn subjects(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("subjects", value);
        self
    }

    pub fn danmaku(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("danmaku", value);
        self
    }

    pub fn subtitles(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("subtitles", value);
        self
    }

    pub fn caption_layout(mut self, value: impl IntoReactive<Value>) -> Self {
        self.inner = self.inner.prop("captionLayout", value);
        self
    }

    pub fn on_event(mut self, listener: impl Fn(&NativeEvent) + 'static) -> Self {
        self.inner = self.inner.on_native_event(listener);
        self
    }

    pub fn build(self) -> NativeView {
        self.inner
    }
}
