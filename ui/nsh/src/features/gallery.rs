use super::*;
use mobile_client::rich::{Picture, thumbnail};
use ui_nsh_widgets::gallery::{self, Lightbox};

#[derive(Clone, Copy)]
pub(crate) struct Gallery(Lightbox);

impl Gallery {
    pub fn new(shell: Shell) -> Self {
        Self(Lightbox::new(
            shell.tv,
            shell.keys,
            crate::kit::transition::overlay,
        ))
    }
    pub fn show(self, pictures: Vec<Picture>, index: usize) {
        self.0.show(
            pictures
                .into_iter()
                .map(|p| gallery::Picture {
                    thumbnail: thumbnail(&p.url, 96),
                    url: p.url,
                    size: p.size,
                })
                .collect(),
            index,
        );
    }
    pub fn visible(self) -> bool {
        self.0.visible()
    }
    pub fn key(self, key: &str) -> bool {
        self.0.key(key)
    }
    pub fn view(self) -> impl IntoElement {
        self.0.view()
    }
}
