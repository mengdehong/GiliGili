use super::*;

#[derive(Clone, Copy, Deserialize)]
pub(super) struct CaptionBounds {
    rect: [f32; 4],
    start: f32,
    travel: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    start: f32,
    travel: f32,
}

impl CaptionBounds {
    fn hit(self, x: f32, y: f32, height: f32) -> Option<Drag> {
        let [left, top, right, bottom] = self.rect;
        if !(0.0..=1.0).contains(&self.start)
            || !(0.0..=1.0).contains(&self.travel)
            || !(0.0..=1.0).contains(&left)
            || !(0.0..=1.0).contains(&top)
            || !(left..=1.).contains(&right)
            || !(top..=1.).contains(&bottom)
            || !(left..right).contains(&x)
            || !(top..bottom).contains(&y)
        {
            return None;
        }
        let travel = self.travel * height;
        (travel.is_finite() && travel > 1.).then_some(Drag {
            start: self.start,
            travel,
        })
    }
}

impl Drag {
    fn location(self, dy: f32) -> u8 {
        ((self.start + dy / self.travel).clamp(0., 1.) * 100.).round() as u8
    }

    pub(super) fn update(self, player: Player, dy: f32) {
        player.caption_preview.set(Some(self.location(dy)));
    }
}

impl Player {
    pub(super) fn drag_captions(self) -> bool {
        self.shell.caption_drag
            && self.shell.policy().is_tablet()
            && self.shell.preferences.with(|p| p.drag_captions)
            && self.captions.active.get().is_some()
            && !self.lock.active.get()
            && !self.shell.in_pip.get()
            && !self.audio_only()
    }

    pub(super) fn caption_rect(self, data: &Value) {
        if self.id.get() != 0 && data["id"].as_i64() == Some(self.id.get()) {
            self.caption_bounds
                .replace(serde_json::from_value(data.clone()).ok());
        }
    }

    pub(super) fn start_caption_drag(
        self,
        point: Point<Points>,
        width: f32,
        height: f32,
    ) -> Option<Drag> {
        let bounds = self.caption_bounds.get()?;
        if !untracked(|| self.drag_captions())
            || self.selecting()
            || self.error.get_untracked().is_some()
        {
            return None;
        }
        bounds.hit(point.x.0 / width, point.y.0 / height, height)
    }

    pub(super) fn finish_caption_drag(self) {
        let Some(value) = self.caption_preview.get_untracked() else {
            return;
        };
        self.caption_preview.set(None);
        if !untracked(|| self.drag_captions()) {
            return;
        }
        let position = CaptionPosition::Custom(value);
        if self.captions.position.get_untracked() == position {
            return;
        }
        self.captions.position.set(position);
        let owner = Owner::current();
        self.shell.owner.run(|| {
            spawn(async move {
                let client = self.shell.client.get();
                let result = client.save_caption_position(value).await;
                self.shell.preferences.set(client.preferences());
                if result.is_err()
                    && owner.is_live()
                    && self.captions.position.get_untracked() == position
                {
                    self.message("字幕位置仅本次生效，未能保存");
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_drag_uses_the_visible_glyph_and_fitted_video_travel() {
        let bounds = CaptionBounds {
            rect: [0.32, 0.6, 0.68, 0.7],
            start: 0.75,
            travel: 0.5,
        };
        assert!(bounds.hit(0.2, 0.65, 800.).is_none());
        assert!(bounds.hit(0.5, 0.45, 800.).is_none());
        assert!(bounds.hit(0.5, 0.65, 0.).is_none());
        let drag = bounds.hit(0.5, 0.65, 800.).unwrap();
        assert_eq!(drag.location(-100.), 50);
        assert_eq!(drag.location(-900.), 0);
        assert_eq!(drag.location(400.), 100);
    }
}
