use app_core::space::content::ContentKind;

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
