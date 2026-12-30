#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Badge {
    pub label: &'static str,
    pub path: &'static str,
    pub svg: &'static str,
    pub width: u8,
}

macro_rules! level {
    ($number:literal, $digit:literal) => {
        Badge {
            label: concat!("LV", $number),
            path: concat!("levels/", $number, ".svg"),
            width: 22,
            svg: concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="22" height="11" viewBox="0 0 52 26">"#,
                r#"<path fill="none" stroke="currentColor" stroke-width="2.5" stroke-linejoin="round" stroke-linecap="round" d="M3 4.5V21.5H13M17 4.5V15.5L23 21.5L29 15.5V4.5"#,
                $digit,
                r#""/></svg>"#,
            ),
        }
    };
}

pub const REGULAR: [Badge; 7] = [
    level!(0, "M37 5H47V21.5H37Z"),
    level!(1, "M39 5H42V21.5M38.5 21.5H45.5"),
    level!(2, "M37 5H47V13H37V21.5H47"),
    level!(3, "M37 5H47V21.5H37M37 13H47"),
    level!(4, "M37 5V13H47M47 5V21.5"),
    level!(5, "M47 5H37V13H47V21.5H37"),
    level!(6, "M47 5H37V21.5H47V13H37"),
];

pub const SENIOR: Badge = Badge {
    label: "LV6 硬核会员",
    path: "levels/6-senior.svg",
    svg: include_str!("../../../../assets/icons/custom/level-6-senior.svg"),
    width: 30,
};

pub fn all() -> impl Iterator<Item = Badge> {
    REGULAR.into_iter().chain([SENIOR])
}
