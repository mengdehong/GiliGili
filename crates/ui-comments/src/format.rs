use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    num::NonZeroU64,
    ops::Range,
};

use app_core::{
    comments::CommentLink,
    links::{LinkTarget, SHOP_SHORT_LINK_PREFIX, VideoId},
    pgc::SeasonLink,
};
use chrono::{DateTime, Datelike, Local, NaiveDateTime};
use url::Url;

use ui_core::content_links;

pub(super) struct CommentBody<'a> {
    pub text: Cow<'a, str>,
    pub spans: Vec<InlineSpan<'a>>,
    pub chips: Vec<(String, Url)>,
}

pub(super) struct InlineSpan<'a> {
    pub range: Range<usize>,
    pub title: Option<Cow<'a, str>>,
    pub icon: Option<InlineIcon<'a>>,
    pub action: InlineAction,
}

pub(super) enum InlineIcon<'a> {
    Remote(&'a str),
    Video,
    Comment,
}

enum InlineLink {
    Video(VideoId),
    Comment,
    Season,
    Short,
}

impl InlineLink {
    fn from_url(url: &Url) -> Option<Self> {
        let target = LinkTarget::parse(url.as_str())?;
        if target.comment_anchor().is_some() {
            return Some(Self::Comment);
        }
        match target {
            LinkTarget::Video(link) => Some(Self::Video(link.id)),
            LinkTarget::Page(url) if is_bangumi(SeasonLink::from_url(&url)) => Some(Self::Season),
            LinkTarget::Short(url) if is_bangumi(SeasonLink::from_short_url(&url)) => Some(Self::Season),
            LinkTarget::Short(url) if !is_shop_short(&url) => Some(Self::Short),
            _ => None,
        }
    }

    fn presentation<'a>(
        &self,
        link: Option<&'a CommentLink>,
    ) -> (Option<Cow<'a, str>>, Option<InlineIcon<'a>>) {
        let title = link.and_then(|link| link.title.as_deref()).map(Cow::Borrowed);
        let icon = link.and_then(|link| link.icon.as_deref()).map(InlineIcon::Remote);
        match self {
            Self::Comment => (Some(Cow::Borrowed("查看评论")), Some(InlineIcon::Comment)),
            Self::Video(id) => {
                let title = title.unwrap_or_else(|| {
                    Cow::Owned(match id {
                        VideoId::Bv(id) => id.to_string(),
                        VideoId::Av(id) => format!("av{id}"),
                    })
                });
                (Some(title), icon.or(Some(InlineIcon::Video)))
            }
            Self::Season | Self::Short => (title, icon),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum InlineAction {
    Open(Url),
    Seek(u64),
}

pub(super) fn comment_body<'a>(
    message: &'a str,
    supplied: &'a BTreeMap<String, CommentLink>,
    timestamps: bool,
) -> CommentBody<'a> {
    let mut chips = Vec::new();
    let mut spans = Vec::new();
    let mut seen = HashSet::new();
    let mut body = String::new();
    let mut consumed = 0;
    for (range, url) in content_links::in_prose_with_video_ids(message) {
        let raw = &message[range.clone()];
        let before = &message[consumed..range.start];
        consumed = range.end;
        let entry = supplied
            .get_key_value(raw)
            .or_else(|| supplied.get_key_value(url.as_str()))
            .or_else(|| supplied.iter().find(|(_, link)| link.url == url));
        let supplied_url = entry.map(|(_, link)| &link.url).filter(|target| **target != url);
        let inline = if let Some((_, link)) = entry
            && is_shop_short(&url)
            && (link.title.is_some() || link.icon.is_some())
        {
            Some((&link.url, InlineLink::Short))
        } else {
            inline_link(&url, supplied_url)
        };
        if let Some((target, kind)) = inline {
            body.push_str(before);
            let start = body.len();
            body.push_str(raw);
            seen.insert(target.clone());
            if let Some(supplied_url) = supplied_url {
                seen.insert(supplied_url.clone());
            }
            let (title, icon) = kind.presentation(entry.map(|(_, link)| link));
            spans.push(InlineSpan {
                range: start..body.len(),
                title,
                icon,
                action: InlineAction::Open(target.clone()),
            });
        } else {
            body.push_str(before.trim_end_matches([' ', '\t']));
            let target = supplied_url.unwrap_or(&url);
            if seen.insert(target.clone()) {
                let label = entry.map_or(raw, |(token, link)| link.title.as_deref().unwrap_or(token));
                chips.push((link_label(label), target.clone()));
            }
        }
    }
    let text = if consumed == 0 {
        Cow::Borrowed(message)
    } else {
        body.push_str(&message[consumed..]);
        Cow::Owned(if spans.is_empty() {
            body.trim().to_owned()
        } else {
            body
        })
    };
    for (token, link) in supplied {
        if seen.insert(link.url.clone()) {
            chips.push((link_label(link.title.as_deref().unwrap_or(token)), link.url.clone()));
        }
    }
    if timestamps {
        spans.extend(content_links::timecodes(&text).map(|(range, seconds)| InlineSpan {
            range,
            title: None,
            icon: None,
            action: InlineAction::Seek(seconds),
        }));
    }
    CommentBody { text, spans, chips }
}

fn inline_link<'a>(url: &'a Url, supplied: Option<&'a Url>) -> Option<(&'a Url, InlineLink)> {
    if is_shop_short(url) {
        return None;
    }
    let source = InlineLink::from_url(url);
    let supplied = supplied.and_then(|url| Some((url, InlineLink::from_url(url)?)));
    match (source, supplied) {
        (Some(kind @ InlineLink::Comment), _) => Some((url, kind)),
        (_, Some(target @ (_, InlineLink::Comment))) => Some(target),
        (Some(kind @ InlineLink::Video(_)), _) => Some((url, kind)),
        (source, supplied) => supplied.or_else(|| Some((url, source?))),
    }
}

fn is_bangumi(season: Option<SeasonLink>) -> bool {
    matches!(season, Some(SeasonLink::Season(_) | SeasonLink::Episode(_)))
}

fn is_shop_short(url: &Url) -> bool {
    url.as_str()
        .split_once("://")
        .is_some_and(|(_, address)| address.starts_with(SHOP_SHORT_LINK_PREFIX))
}

fn link_label(label: &str) -> String {
    label
        .split_once("://")
        .filter(|(scheme, _)| {
            ["http", "https", "bilibili"]
                .iter()
                .any(|prefix| scheme.eq_ignore_ascii_case(prefix))
        })
        .map_or(label, |(_, address)| address)
        .to_owned()
}

pub(super) fn unicode_math(input: &str) -> String {
    let mut delimiters = Vec::new();
    let mut chars = input.char_indices().peekable();
    let mut escaped = false;
    while let Some((start, ch)) = chars.next() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '$' {
            let mut width = 1_usize;
            while chars.next_if(|&(_, ch)| ch == '$').is_some() {
                width += 1;
            }
            delimiters.push((start, width));
        }
    }

    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;
    let mut index = 0;
    while let Some((&(open, width), &(close, close_width))) =
        delimiters.get(index).zip(delimiters.get(index + 1))
    {
        index += 1;
        let leftover = close_width.saturating_sub(width);
        let split = (1..=2).contains(&leftover)
            && delimiters.get(index + 1).is_some_and(|&(_, next)| next == leftover);
        if width > 2 || width != close_width && !split {
            continue;
        }
        let body = &input[open + width..close];
        let end = close + width;
        if body.trim().is_empty() || width == 1 && currency(body, &input[end..]) {
            continue;
        }
        if let Some(rendered) = (Math { rest: body }).sequence(None, 0) {
            result.push_str(&input[cursor..open]);
            result.push_str(&rendered);
            cursor = end;
            if split {
                delimiters[index] = (end, leftover);
                continue;
            }
        } else if split {
            continue;
        }
        index += 1;
    }
    result.push_str(&input[cursor..]);
    result
}

fn currency(body: &str, after: &str) -> bool {
    let rest = body.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ','));
    if rest.len() == body.len() {
        return false;
    }
    let next_amount = after.starts_with(|c: char| c.is_ascii_digit());
    if rest.is_empty() {
        return next_amount;
    }
    rest.starts_with(|c: char| {
        c.is_whitespace() || matches!(c, '，' | '、' | '。' | '！' | '？' | '；' | '：')
    }) && (next_amount
        || body.ends_with(char::is_whitespace)
            && after
                .trim_start()
                .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '\\'))
        && !rest
            .replace("\\$", "")
            .contains(['+', '-', '=', '*', '/', '^', '_', '\\', '{', '}', '(', ')'])
}

struct Math<'a> {
    rest: &'a str,
}

impl Math<'_> {
    fn next(&mut self) -> Option<char> {
        let ch = self.rest.chars().next()?;
        self.rest = &self.rest[ch.len_utf8()..];
        Some(ch)
    }

    fn sequence(&mut self, close: Option<char>, depth: usize) -> Option<String> {
        if depth > 32 {
            return None;
        }
        let mut result = String::new();
        while let Some(ch) = self.next() {
            if Some(ch) == close {
                return Some(result);
            }
            if matches!(ch, '^' | '_') {
                let argument = self.argument(depth + 1)?;
                result.push_str(&script(ch, &argument));
            } else {
                self.atom(ch, depth, &mut result)?;
            }
        }
        close.is_none().then_some(result)
    }

    fn atom(&mut self, ch: char, depth: usize, result: &mut String) -> Option<()> {
        match ch {
            '{' => result.push_str(&self.sequence(Some('}'), depth + 1)?),
            '}' => return None,
            '\\' => self.command(depth + 1, result)?,
            _ => result.push(ch),
        }
        Some(())
    }

    fn argument(&mut self, depth: usize) -> Option<String> {
        if depth > 32 {
            return None;
        }
        self.rest = self.rest.trim_start();
        let ch = self.next()?;
        if matches!(ch, '_' | '^') {
            return None;
        }
        let mut result = String::new();
        self.atom(ch, depth, &mut result)?;
        Some(result)
    }

    fn command(&mut self, depth: usize, result: &mut String) -> Option<()> {
        let source = self.rest;
        let tail = source.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let name = &source[..source.len() - tail.len()];
        if name.is_empty() {
            let ch = self.next()?;
            match ch {
                ',' | ':' | ';' | ' ' => result.push(' '),
                '!' => {}
                '{' | '}' | '$' | '%' | '#' | '&' | '_' | '|' => result.push(ch),
                _ => result.extend(['\\', ch]),
            }
            return Some(());
        }

        self.rest = tail.trim_start();
        if let Some(symbol) = symbol(name) {
            result.push_str(symbol);
            return Some(());
        }

        match name {
            "frac" | "dfrac" | "tfrac" | "binom" | "dbinom" | "tbinom" => {
                let a = self.argument(depth)?;
                let b = self.argument(depth)?;
                if name.ends_with("binom") {
                    result.push_str(&format!("C({a}, {b})"));
                } else {
                    result.push_str(&format!("{}/{}", fraction_part(&a), fraction_part(&b)));
                }
            }
            "sqrt" => {
                if let Some(tail) = self.rest.strip_prefix('[') {
                    self.rest = tail;
                    result.push_str(&script('^', &self.sequence(Some(']'), depth)?));
                }
                let radicand = self.argument(depth)?;
                result.push('√');
                if radicand.chars().count() == 1 || radicand.bytes().all(|c| c.is_ascii_digit()) {
                    result.push_str(&radicand);
                } else {
                    result.push_str(&format!("({radicand})"));
                }
            }
            "text" | "textrm" | "textbf" | "textit" | "mathrm" | "operatorname" => {
                result.push_str(&self.argument(depth)?);
            }
            "mathbb" | "mathbf" | "mathit" | "mathcal" | "mathfrak" => {
                let body = self.argument(depth)?;
                result.extend(body.chars().map(|ch| math_style(name, ch)));
            }
            "hat" | "bar" | "overline" | "vec" | "dot" | "ddot" | "tilde" => {
                let accent = match name {
                    "hat" => '\u{0302}',
                    "vec" => '\u{20d7}',
                    "dot" => '\u{0307}',
                    "ddot" => '\u{0308}',
                    "tilde" => '\u{0303}',
                    _ => '\u{0305}',
                };
                result.extend(self.argument(depth)?.chars().flat_map(|c| [c, accent]));
            }
            "left" | "right" | "middle" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" => {
                if let Some(tail) = self.rest.strip_prefix('.') {
                    self.rest = tail;
                }
            }
            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "log" | "ln" | "exp" | "lim" | "min"
            | "max" | "det" | "gcd" => {
                result.push_str(name);
                if self.rest.len() < tail.len() {
                    result.push(' ');
                }
            }
            "pmod" => result.push_str(&format!("(mod {})", self.argument(depth)?)),
            "bmod" => result.push_str(" mod "),
            _ => {
                self.rest = tail;
                loop {
                    let remaining = self.rest.trim_start();
                    let Some(open) = remaining.chars().next().filter(|&c| matches!(c, '{' | '[')) else {
                        break;
                    };
                    self.rest = &remaining[1..];
                    self.sequence(Some(if open == '{' { '}' } else { ']' }), depth)?;
                }
                result.push('\\');
                result.push_str(&source[..source.len() - self.rest.len()]);
            }
        }
        Some(())
    }
}

fn script(marker: char, argument: &str) -> String {
    let (plain, converted) = if marker == '^' {
        (
            "0123456789+-=()abcdefghijklmnoprstuvwxyzABDEGHIJKLMNOPRTUVWαβγδεθιφχ",
            "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵅᵝᵞᵟᵋᶿᶥᵠᵡ",
        )
    } else {
        (
            "0123456789+-=()aehijklmnoprstuvxβγρφχ",
            "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓᵦᵧᵨᵩᵪ",
        )
    };
    argument
        .chars()
        .map(|ch| {
            plain
                .chars()
                .position(|c| c == ch)
                .and_then(|i| converted.chars().nth(i))
        })
        .collect::<Option<String>>()
        .unwrap_or_else(|| format!("{marker}({argument})"))
}

fn fraction_part(value: &str) -> String {
    if value.chars().count() > 1 && value.contains(['+', '-', '−', '=', '/', ' ']) {
        format!("({value})")
    } else {
        value.to_owned()
    }
}

fn math_style(style: &str, ch: char) -> char {
    let (upper, lower, digit, exceptions) = match style {
        "mathbb" => (0x1d538, 0x1d552, Some(0x1d7d8), "CℂHℍNℕPℙQℚRℝZℤ"),
        "mathbf" => (0x1d400, 0x1d41a, Some(0x1d7ce), ""),
        "mathit" => (0x1d434, 0x1d44e, None, "hℎ"),
        "mathcal" => (0x1d49c, 0x1d4b6, None, "BℬEℰFℱHℋIℐLℒMℳRℛeℯgℊoℴ"),
        "mathfrak" => (0x1d504, 0x1d51e, None, "CℭHℌIℑRℜZℨ"),
        _ => return ch,
    };
    let mut exceptions = exceptions.chars();
    while let Some((base, styled)) = exceptions.next().zip(exceptions.next()) {
        if ch == base {
            return styled;
        }
    }
    let offset = match ch {
        'A'..='Z' => upper + u32::from(ch) - u32::from('A'),
        'a'..='z' => lower + u32::from(ch) - u32::from('a'),
        '0'..='9' if let Some(digit) = digit => digit + u32::from(ch) - u32::from('0'),
        _ => return ch,
    };
    char::from_u32(offset).unwrap_or(ch)
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ϵ",
        "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "vartheta" => "ϑ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "omicron" => "ο",
        "pi" => "π",
        "varpi" => "ϖ",
        "rho" => "ρ",
        "varrho" => "ϱ",
        "sigma" => "σ",
        "varsigma" => "ς",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" => "ϕ",
        "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "times" => "×",
        "div" => "÷",
        "cdot" => "·",
        "ast" => "∗",
        "pm" => "±",
        "mp" => "∓",
        "le" | "leq" => "≤",
        "ge" | "geq" => "≥",
        "ne" | "neq" => "≠",
        "ll" => "≪",
        "gg" => "≫",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "simeq" => "≃",
        "cong" => "≅",
        "propto" => "∝",
        "infty" => "∞",
        "sum" => "∑",
        "prod" => "∏",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "partial" => "∂",
        "nabla" => "∇",
        "forall" => "∀",
        "exists" => "∃",
        "neg" | "lnot" => "¬",
        "emptyset" | "varnothing" => "∅",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "to" | "rightarrow" => "→",
        "gets" | "leftarrow" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "uparrow" => "↑",
        "downarrow" => "↓",
        "angle" => "∠",
        "perp" => "⊥",
        "parallel" => "∥",
        "circ" => "∘",
        "degree" => "°",
        "ldots" | "dots" => "…",
        "cdots" => "⋯",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "lvert" | "rvert" | "vert" => "|",
        "lVert" | "rVert" | "Vert" => "‖",
        "quad" => "\u{2003}",
        "qquad" => "\u{2003}\u{2003}",
        "limits" | "nolimits" | "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" => "",
        _ => return None,
    })
}

pub(super) fn only_mentions(message: &str, mentions: &BTreeMap<String, NonZeroU64>) -> bool {
    let mut remaining = message.trim_start();
    if let Some(reply) = remaining.strip_prefix("回复")
        && let Some(after_name) = tagged_name(reply.trim_start(), mentions, |ch| {
            ch.is_whitespace() || matches!(ch, ':' | '：')
        })
        && let Some(body) = after_name.trim_start().strip_prefix([':', '：'])
    {
        remaining = body.trim_start();
    }

    let mut found = false;
    while !remaining.is_empty() {
        let Some(rest) = tagged_name(remaining, mentions, |ch| ch.is_whitespace() || ch == '@') else {
            return false;
        };
        found = true;
        remaining = rest.trim_start();
    }
    found
}

fn tagged_name<'a>(
    text: &'a str,
    mentions: &BTreeMap<String, NonZeroU64>,
    boundary: impl Fn(char) -> bool,
) -> Option<&'a str> {
    let text = text.strip_prefix('@')?;
    mentions
        .keys()
        .filter(|name| !name.is_empty())
        .filter_map(|name| text.strip_prefix(name))
        .filter(|rest| rest.chars().next().is_none_or(&boundary))
        .min_by_key(|rest| rest.len())
}

pub(super) fn timestamp(seconds: u64) -> String {
    posted_time(seconds).map_or_else(String::new, |time| time.format("%Y-%m-%d %H:%M").to_string())
}

pub(super) fn timestamp_label(seconds: u64) -> String {
    posted_time(seconds).map_or_else(String::new, |time| {
        let pattern = if time.year() == Local::now().year() {
            "%m-%d %H:%M"
        } else {
            "%Y-%m-%d %H:%M"
        };
        time.format(pattern).to_string()
    })
}

fn posted_time(seconds: u64) -> Option<NaiveDateTime> {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .and_then(|utc| {
            let offset = *utc.with_timezone(&Local).offset();
            utc.naive_utc().checked_add_offset(offset)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str) -> CommentLink {
        CommentLink {
            url: Url::parse(url).unwrap(),
            title: None,
            icon: None,
        }
    }

    #[test]
    fn external_links_keep_their_deduplicated_footer_chips() {
        let url = "https://example.org/page";
        let supplied =
            BTreeMap::from([("相关视频".into(), link(url)), ("另一个标题".into(), link(url))]);
        let message = format!("首曝 {url}，预告见 {url}。");
        let body = comment_body(&message, &supplied, false);
        assert_eq!(body.text, "首曝，预告见。");
        assert_eq!(body.chips.len(), 1);
        assert_eq!(body.chips[0].1.as_str(), url);
    }

    #[test]
    fn comment_links_include_recognized_app_urls_from_messages_and_the_api() {
        let raw = "bilibili://video/123?p=2&t=37";
        let message = format!("预告见 {raw}。bilibili://unsupported/123");
        let supplied = BTreeMap::from([
            ("预告".into(), link(raw)),
            ("作者".into(), link("bilibili://space/456")),
        ]);
        let body = comment_body(&message, &supplied, false);
        assert_eq!(body.text, message);
        assert_eq!(body.spans[0].title.as_deref(), Some("av123"));
        assert_eq!(body.spans[0].action, InlineAction::Open(link(raw).url));
        assert_eq!(
            body.chips
                .iter()
                .map(|(label, url)| (label.as_str(), url.as_str()))
                .collect::<Vec<_>>(),
            [("作者", "bilibili://space/456")]
        );
    }

    #[test]
    fn keeps_bangumi_links_in_place_and_seeks_only_video_timecodes() {
        let episode = "https://b23.tv/ep173181";
        let season = "https://b23.tv/ss1512";
        let message = format!(
            "[派对]\n0:50 {episode} 雏鹤爱\n1:01{season} 泽村英梨梨\n111. 普通文本\n2:50 {episode}"
        );
        let supplied = BTreeMap::from([(
            episode.into(),
            CommentLink {
                title: Some("龙王的工作！".into()),
                icon: Some("https://i0.hdslb.com/play.png".into()),
                ..link(episode)
            },
        )]);
        let body = comment_body(&message, &supplied, true);
        assert_eq!(body.text, message);
        assert!(body.chips.is_empty());
        let mut spans = body.spans;
        spans.sort_by_key(|span| span.range.start);
        assert_eq!(
            spans
                .iter()
                .map(|span| &message[span.range.clone()])
                .collect::<Vec<_>>(),
            ["0:50", episode, "1:01", season, "2:50", episode]
        );
        assert_eq!(spans[0].action, InlineAction::Seek(50));
        assert_eq!(spans[1].action, InlineAction::Open(link(episode).url));
        assert_eq!(spans[1].title.as_deref(), Some("龙王的工作！"));
        assert_eq!(spans[2].action, InlineAction::Seek(61));
        assert_eq!(spans[3].title, None);
        assert_eq!(comment_body(&message, &supplied, false).spans.len(), 3);

        let emote = app_core::comments::Emote {
            token: "[派对]".into(),
            label: "派对".into(),
            url: "https://i0.hdslb.com/emote.png".into(),
            size: app_core::comments::EmoteSize::Small,
        };
        let rendered = super::super::inline::Message::with_spans(
            &body.text,
            &BTreeMap::from([(emote.token.clone(), emote)]),
            ui_kit::ui::BASE_REM_SIZE,
            spans,
        );
        assert_eq!(
            rendered.actions().map(|(label, _)| label).collect::<Vec<_>>(),
            ["0:50", "龙王的工作！", "1:01", season, "2:50", "龙王的工作！"]
        );
        assert!(rendered.text().contains("龙王的工作！ 雏鹤爱\n1:01"));
    }

    #[test]
    fn promotes_video_and_comment_targets_without_losing_explicit_navigation() {
        let bvid = "BV1gciBYWE8H";
        let video = "https://www.bilibili.com/video/BV1gciBYWE8H";
        let part = "https://b23.tv/BV1gciBYWE8H?p=2&t=90";
        let reply = "https://www.bilibili.com/video/BV1gciBYWE8H#reply123";
        let shared_reply = "bilibili://comment/detail/1/113605760516428/123?anchor=124";
        let short_reply = "https://b23.tv/reply-example";
        let unknown = "https://b23.tv/cm-cmt-1-1Swr5ybn5G5";
        let shop = "https://b23.tv/mall-example";
        let message = format!("{bvid}、av123、{part}、{reply}、{short_reply}、{unknown}\n商品 {shop}");
        let supplied = BTreeMap::from([
            (bvid.into(), CommentLink { title: Some("视频标题".into()), ..link(video) }),
            (part.into(), link(video)),
            (reply.into(), link(video)),
            (short_reply.into(), link(shared_reply)),
        ]);
        let body = comment_body(&message, &supplied, false);
        assert_eq!(body.chips.iter().map(|(_, url)| url.as_str()).collect::<Vec<_>>(), [shop]);
        let rendered = super::super::inline::Message::with_spans(
            &body.text,
            &BTreeMap::new(),
            ui_kit::ui::BASE_REM_SIZE,
            body.spans,
        );
        let actions = rendered.actions().collect::<Vec<_>>();
        assert_eq!(
            actions.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
            ["视频标题", "av123", bvid, "查看评论", "查看评论", unknown]
        );
        assert_eq!(actions[2].1, &InlineAction::Open(link(part).url));
        assert_eq!(actions[3].1, &InlineAction::Open(link(reply).url));
        assert_eq!(actions[4].1, &InlineAction::Open(link(shared_reply).url));
    }

    #[test]
    fn renders_reservation_and_product_labels_at_their_original_positions() {
        let reservation = "https://b23.tv/reservation";
        let product = "https://b23.tv/mall-coupon";
        let destination = "https://gaoneng.bilibili.com/tetris/page/?pageId=42";
        let message = format!("{product} 商品说明\n游戏上线！ {reservation}");
        let supplied = BTreeMap::from([
            (
                product.into(),
                CommentLink {
                    title: Some("领取优惠券".into()),
                    ..link(destination)
                },
            ),
            (
                reservation.into(),
                CommentLink {
                    title: Some("立即预约".into()),
                    ..link(reservation)
                },
            ),
        ]);
        let body = comment_body(&message, &supplied, false);
        assert!(body.chips.is_empty());
        let rendered = super::super::inline::Message::with_spans(
            &body.text,
            &BTreeMap::new(),
            ui_kit::ui::BASE_REM_SIZE,
            body.spans,
        );
        assert_eq!(rendered.text().as_ref(), "领取优惠券 商品说明\n游戏上线！ 立即预约");
        assert_eq!(
            rendered.actions().next(),
            Some(("领取优惠券", &InlineAction::Open(link(destination).url)))
        );
    }

    #[test]
    fn math_keeps_non_formula_text_and_preserves_unknown_macros() {
        assert_eq!(
            unicode_math(
                r"价格 $10 到 $20，\$ 保留。公式 $\alpha_i^2+\frac{1+x}{\sqrt[3]{8}}$，$$\mathbb{R}\cup\{0\}$$，$\custom{\alpha}$"
            ),
            r"价格 $10 到 $20，\$ 保留。公式 αᵢ²+(1+x)/³√8，ℝ∪{0}，\custom{\alpha}"
        );
        assert_eq!(unicode_math(r"原样 $\frac{1}{2$ 和 $"), r"原样 $\frac{1}{2$ 和 $");
        assert_eq!(unicode_math(r"$x^2$ 与 \$x$"), r"x² 与 \$x$");
        assert_eq!(unicode_math(r"$x^2$$y_2$ / $$1+2$$$z^3$"), "x²y₂ / 1+2z³");
        assert_eq!(unicode_math("$5、$10、$20"), "$5、$10、$20");
    }

    #[test]
    fn mentions_require_actual_names_and_a_nonempty_body() {
        let uid = NonZeroU64::new(1).unwrap();
        let mentions =
            BTreeMap::from([("小明".into(), uid), ("小明 同学".into(), uid), ("Alice".into(), uid)]);
        assert!(only_mentions(" @小明 同学 @Alice\n", &mentions));
        assert!(only_mentions("回复 @小明 同学： @Alice@小明", &mentions));
        assert!(!only_mentions("回复 @小明:", &mentions));
        assert!(!only_mentions("@小明 后续文字", &mentions));
        assert!(!only_mentions("@Alice@example.com", &mentions));
        assert!(!only_mentions("@Alice2", &mentions));
        assert!(!only_mentions("@普通文本", &mentions));
    }
}
