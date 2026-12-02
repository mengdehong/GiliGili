use url::Url;

#[derive(Clone, Debug)]
pub enum ArticleBlock {
    Text {
        kind: TextKind,
        spans: Vec<ArticleSpan>,
    },
    Image(ArticleImage),
    Rule,
}

#[derive(Clone, Debug)]
pub struct ArticleImage {
    pub still: String,
    pub motion: Option<Url>,
    pub size: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum TextKind {
    #[default]
    Paragraph,
    Heading,
    Quote,
    Code,
}

#[derive(Clone, Debug, Default)]
pub struct ArticleSpan {
    pub text: String,
    pub link: Option<Url>,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
}
