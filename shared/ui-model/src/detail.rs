#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoinChoice {
    Waiting,
    Available,
    Insufficient,
    Limit { remaining: u8 },
}

impl CoinChoice {
    pub fn subtitle(self, count: u8) -> &'static str {
        match self {
            Self::Waiting => "正在确认额度…",
            Self::Limit { remaining: 1 } => "还可补投 1 枚",
            Self::Limit { .. } => "已达投币上限",
            Self::Insufficient => "余额不足",
            Self::Available if count == 1 => "小小心意",
            Self::Available => "大力支持 · 推荐",
        }
    }
}
