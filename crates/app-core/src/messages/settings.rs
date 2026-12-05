#[derive(Clone, Copy, Debug)]
pub struct ChatSettings {
    pub push: Option<bool>,
    pub muted: bool,
    pub pinned: bool,
    pub blocked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportReason {
    Explicit,
    Political,
    Illegal,
    Spam,
    Harassment,
    Fraud,
    Other,
}

impl ReportReason {
    pub const ALL: [Self; 7] = [
        Self::Explicit,
        Self::Political,
        Self::Illegal,
        Self::Spam,
        Self::Harassment,
        Self::Fraud,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Explicit => "色情低俗",
            Self::Political => "政治敏感",
            Self::Illegal => "违法有害",
            Self::Spam => "广告骚扰",
            Self::Harassment => "人身攻击",
            Self::Fraud => "诈骗",
            Self::Other => "其他问题",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessagePreference {
    Toggle(MessageToggle, bool),
    Audience(MessageAudienceSetting, MessageAudience),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageToggle {
    PrivateAlerts,
    InterceptSuspicious,
    ReceiveGroup,
    FoldGroup,
    ReceiveUnfollowed,
    FoldUnfollowed,
    LikeAlerts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAudienceSetting {
    Reply,
    Mention,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAudience {
    Everyone,
    Followed,
    Nobody,
}

#[derive(Clone, Debug)]
pub struct MessageKeywords {
    pub words: Vec<String>,
    pub max_length: usize,
    pub max_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeywordInputError {
    Empty,
    TooLong { max: usize },
    TooMany { max: usize },
}

impl MessageKeywords {
    pub fn candidate<'a>(&self, value: &'a str) -> Result<&'a str, KeywordInputError> {
        if self.words.len() >= self.max_count {
            return Err(KeywordInputError::TooMany {
                max: self.max_count,
            });
        }

        let value = value.trim();
        if value.is_empty() {
            return Err(KeywordInputError::Empty);
        }
        if value.encode_utf16().count() > self.max_length {
            return Err(KeywordInputError::TooLong {
                max: self.max_length,
            });
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_length_limit_counts_trimmed_utf16_units() {
        let keywords = MessageKeywords {
            words: Vec::new(),
            max_length: 20,
            max_count: 200,
        };
        let exact = "abcdefghijklmnopqrst";
        assert_eq!(keywords.candidate(&format!(" {exact} ")), Ok(exact));
        assert_eq!(
            keywords.candidate("abcdefghijklmnopqrstu"),
            Err(KeywordInputError::TooLong { max: 20 })
        );

        let exact = "😀".repeat(10);
        assert_eq!(keywords.candidate(&exact), Ok(exact.as_str()));
        assert_eq!(
            keywords.candidate(&format!("{exact}a")),
            Err(KeywordInputError::TooLong { max: 20 })
        );
        assert_eq!(keywords.candidate("  "), Err(KeywordInputError::Empty));
    }

    #[test]
    fn full_keyword_list_rejects_candidates_even_with_empty_input() {
        let mut keywords = MessageKeywords {
            words: vec!["first".into()],
            max_length: 20,
            max_count: 2,
        };
        assert_eq!(keywords.candidate("second"), Ok("second"));

        keywords.words.push("second".into());
        for input in ["", "third"] {
            assert_eq!(
                keywords.candidate(input),
                Err(KeywordInputError::TooMany { max: 2 })
            );
        }
    }
}
