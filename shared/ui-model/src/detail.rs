use app_core::{space::account::CoinBalance, video::CoinAmount};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoinChoice {
    Waiting,
    Available,
    Insufficient,
    Limit { remaining: u8 },
}

impl CoinChoice {
    pub fn evaluate(submitted: Option<u8>, balance: Option<CoinBalance>, amount: CoinAmount) -> Self {
        let Some(submitted) = submitted else {
            return Self::Waiting;
        };
        if !amount.fits(submitted) {
            return Self::Limit {
                remaining: CoinAmount::LIMIT.saturating_sub(submitted),
            };
        }
        if balance.is_some_and(|balance| !balance.covers(amount)) {
            return Self::Insufficient;
        }
        Self::Available
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coin_choice_subtitles_cover_all_states() {
        assert_eq!(CoinChoice::Waiting.subtitle(1), "正在确认额度…");
        assert_eq!(CoinChoice::Limit { remaining: 1 }.subtitle(2), "还可补投 1 枚");
        assert_eq!(CoinChoice::Limit { remaining: 0 }.subtitle(1), "已达投币上限");
        assert_eq!(CoinChoice::Insufficient.subtitle(2), "余额不足");
        assert_eq!(CoinChoice::Available.subtitle(1), "小小心意");
        assert_eq!(CoinChoice::Available.subtitle(2), "大力支持 · 推荐");
    }

    #[test]
    fn coin_choice_evaluates_waiting_limit_balance_and_available_states() {
        let low = CoinBalance::new(1.5);
        let enough = CoinBalance::new(2.0);
        assert_eq!(CoinChoice::evaluate(None, enough, CoinAmount::One), CoinChoice::Waiting);
        assert_eq!(CoinChoice::evaluate(Some(1), enough, CoinAmount::One), CoinChoice::Available);
        assert_eq!(
            CoinChoice::evaluate(Some(1), enough, CoinAmount::Two),
            CoinChoice::Limit { remaining: 1 }
        );
        assert_eq!(
            CoinChoice::evaluate(Some(2), enough, CoinAmount::One),
            CoinChoice::Limit { remaining: 0 }
        );
        assert_eq!(CoinChoice::evaluate(Some(0), low, CoinAmount::One), CoinChoice::Available);
        assert_eq!(CoinChoice::evaluate(Some(0), low, CoinAmount::Two), CoinChoice::Insufficient);
        assert_eq!(CoinChoice::evaluate(Some(0), None, CoinAmount::Two), CoinChoice::Available);
    }
}
