pub const FOLLOW_LABEL: &str = "+ 关注";

pub fn follow_label(following: bool) -> &'static str {
    if following { "已关注" } else { FOLLOW_LABEL }
}
