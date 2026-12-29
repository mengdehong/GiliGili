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
            width: 26,
            svg: concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="26" height="13" viewBox="0 0 52 26">"#,
                r##"<path fill="#5ab8ff" d="M1.5 3H32V1.5Q32 0 33.5 0H50.5Q52 0 52 1.5V24.5Q52 26 50.5 26H1.5Q0 26 0 24.5V4.5Q0 3 1.5 3Z"/>"##,
                r##"<path fill="none" stroke="#fff" stroke-width="3.7" stroke-linejoin="round" stroke-linecap="round" d="M5 7.5V21.5H13M18.5 7.5V16.5L23.5 21.5L28.5 16.5V7.5" />"##,
                r##"<path fill="none" stroke="#fff" stroke-width="3.7" stroke-linejoin="round" stroke-linecap="round" d=""##,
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
    width: 34,
};

pub fn all() -> impl Iterator<Item = Badge> {
    REGULAR.into_iter().chain([SENIOR])
}
