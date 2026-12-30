mod follow;
pub mod levels;

pub use follow::{FOLLOW_LABEL, follow_label};

use app_core::space::{UserLevel, content::ContentKind};

pub fn level_badge(level: UserLevel) -> Option<levels::Badge> {
    match level {
        UserLevel::Senior => Some(levels::SENIOR),
        UserLevel::Regular(number) => levels::REGULAR.get(usize::from(number)).copied(),
    }
}

pub fn has_uploads(sections: &[ContentKind]) -> bool {
    sections
        .iter()
        .any(|kind| matches!(kind, ContentKind::Videos | ContentKind::Articles))
}

pub fn upload_sections(sections: &[ContentKind]) -> Vec<ContentKind> {
    if sections.len() < 2 {
        return Vec::new();
    }
    let mut sections = sections.to_vec();
    if has_uploads(&sections) {
        sections.insert(0, ContentKind::AllUploads);
        sections.sort_by_key(|kind| match kind {
            ContentKind::AllUploads => 0,
            ContentKind::Videos => 1,
            ContentKind::Articles => 2,
            _ => 3,
        });
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_filters_require_multiple_sections() {
        use ContentKind::*;
        assert!(upload_sections(&[]).is_empty());
        assert!(upload_sections(&[Articles]).is_empty());
        assert!(upload_sections(&[Videos]).is_empty());
        assert_eq!(upload_sections(&[Articles, Videos]), [AllUploads, Videos, Articles]);
        assert_eq!(upload_sections(&[Videos, Collections]), [AllUploads, Videos, Collections]);
    }
}
