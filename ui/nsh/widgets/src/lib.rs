mod related;

#[cfg(any(feature = "inline", test))]
pub mod inline;

pub use related::RelatedStyle;
