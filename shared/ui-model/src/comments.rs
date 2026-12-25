mod thread;
pub use thread::{ReplyRow, ThreadMode, reply_rows};

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    num::NonZeroU64,
    ops::Range,
};

use app_core::{
    comments::{CommentLink, CommentLinkKind, Emote, mention_ranges},
    links::{LinkTarget, SHOP_SHORT_LINK_PREFIX, VideoId},
    pgc::SeasonLink,
};
use chrono::{DateTime, Datelike, Local, NaiveDateTime};
use url::Url;

use crate::content_links;

pub const DEFAULT_FOLD_DEPTH: u16 = 3;

#[derive(Default)]
pub struct CommentBody<'a> {
    pub fragments: Vec<Fragment<'a>>,
    pub additional_links: Vec<(String, InlineAction)>,
}

pub enum Fragment<'a> {
    Text(&'a str),
    Emote(&'a Emote),
    Link {
        label: Cow<'a, str>,
        icon: Option<InlineIcon<'a>>,
        action: InlineAction,
    },
}

pub enum InlineIcon<'a> {
    Remote(&'a str),
    Video,
    Comment,
    Search,
    Link,
}

enum InlineLink {
    Video(VideoId),
    Comment,
    Season,
    Short,
    Web,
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
            Self::Web => (None, Some(InlineIcon::Link)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InlineAction {
    Open(Url),
    Mention(NonZeroU64),
    Seek(u64),
}

fn append_fragments<'a>(
    result: &mut Vec<Fragment<'a>>,
    text: &'a str,
    mut matches: Vec<(Range<usize>, Fragment<'a>)>,
) {
    matches.sort_by_key(|(range, _)| (range.start, std::cmp::Reverse(range.end)));
    let mut cursor = 0;
    for (range, part) in matches {
        if range.start < cursor {
            continue;
        }
        if cursor < range.start {
            result.push(Fragment::Text(&text[cursor..range.start]));
        }
        result.push(part);
        cursor = range.end;
    }
    if cursor < text.len() {
        result.push(Fragment::Text(&text[cursor..]));
    }
}

pub fn emote_parts<'a>(message: &'a str, emotes: &'a BTreeMap<String, Emote>) -> Vec<Fragment<'a>> {
    let emotes = emotes
        .values()
        .filter(|emote| !emote.token.is_empty())
        .flat_map(|emote| {
            message
                .match_indices(&emote.token)
                .map(move |(start, token)| (start..start + token.len(), Fragment::Emote(emote)))
        });
    let mut parts = Vec::new();
    append_fragments(&mut parts, message, emotes.collect());
    parts
}

struct Prose<'a> {
    words: Vec<(&'a str, &'a CommentLink)>,
    timestamps: bool,
}

impl<'a> Prose<'a> {
    fn new(supplied: &'a BTreeMap<String, CommentLink>, seen: &HashSet<&Url>, timestamps: bool) -> Self {
        let mut words: Vec<_> = supplied
            .iter()
            .filter(|(token, link)| {
                !token.is_empty() && (link.kind != CommentLinkKind::Regular || !seen.contains(&link.url))
            })
            .map(|(token, link)| (token.as_str(), link))
            .collect();
        words.sort_by_key(|(token, _)| std::cmp::Reverse(token.len()));
        Self { words, timestamps }
    }

    fn append(
        &mut self,
        text: &'a str,
        mentions: &BTreeMap<String, NonZeroU64>,
        fragments: &mut Vec<Fragment<'a>>,
    ) {
        let mentions = mention_ranges(text, mentions).map(|(range, uid)| {
            let label = Cow::Borrowed(&text[range.clone()]);
            (
                range,
                Fragment::Link {
                    label,
                    icon: None,
                    action: InlineAction::Mention(uid),
                },
            )
        });
        let mut matches: Vec<_> = mentions.collect();
        if self.timestamps {
            matches.extend(content_links::timecodes(text).map(|(range, seconds)| {
                let label = Cow::Borrowed(&text[range.clone()]);
                (
                    range,
                    Fragment::Link {
                        label,
                        icon: None,
                        action: InlineAction::Seek(seconds),
                    },
                )
            }));
        }
        self.words.retain(|&(word, link)| {
            for (start, token) in text.match_indices(word) {
                let range = start..start + token.len();
                if matches
                    .iter()
                    .any(|(other, _)| other.start < range.end && range.start < other.end)
                {
                    continue;
                }
                let (icon, once) = match link.kind {
                    CommentLinkKind::Regular => (InlineIcon::Link, false),
                    CommentLinkKind::WordSearch { match_once } => (InlineIcon::Search, match_once),
                };
                matches.push((
                    range,
                    Fragment::Link {
                        label: Cow::Borrowed(token),
                        icon: Some(icon),
                        action: InlineAction::Open(link.url.clone()),
                    },
                ));
                if once {
                    return false;
                }
            }
            true
        });
        append_fragments(fragments, text, matches);
    }
}

pub fn comment_body<'a>(
    message: &'a str,
    emotes: &'a BTreeMap<String, Emote>,
    mentions: &BTreeMap<String, NonZeroU64>,
    supplied: &'a BTreeMap<String, CommentLink>,
    timestamps: bool,
) -> CommentBody<'a> {
    let mut seen = HashSet::new();
    let mut parts = Vec::new();
    for part in emote_parts(message, emotes) {
        let Fragment::Text(text) = part else {
            parts.push(part);
            continue;
        };
        let links = content_links::in_prose_with_video_ids(text).map(|(range, url)| {
            let raw = &text[range.clone()];
            let entry = supplied
                .get(raw)
                .or_else(|| supplied.get(url.as_str()))
                .or_else(|| supplied.values().find(|link| link.url == url))
                .filter(|link| link.kind == CommentLinkKind::Regular);
            let supplied_url = entry.map(|link| &link.url).filter(|target| **target != url);
            let (target, kind) = if let Some(link) = entry
                && is_shop_short(&url)
                && (link.title.is_some() || link.icon.is_some())
            {
                (&link.url, InlineLink::Short)
            } else {
                inline_link(&url, supplied_url).unwrap_or((&url, InlineLink::Web))
            };
            if let Some(link) = entry {
                seen.insert(&link.url);
            }
            let (title, icon) = kind.presentation(entry);
            (
                range,
                Fragment::Link {
                    label: title.unwrap_or(Cow::Borrowed(raw)),
                    icon,
                    action: InlineAction::Open(target.clone()),
                },
            )
        });
        append_fragments(&mut parts, text, links.collect());
    }
    if !timestamps && supplied.is_empty() && mentions.is_empty() {
        return CommentBody { fragments: parts, additional_links: Vec::new() };
    }
    let mut body = CommentBody::default();
    let mut prose = Prose::new(supplied, &seen, timestamps);
    for part in parts {
        match part {
            Fragment::Text(text) => prose.append(text, mentions, &mut body.fragments),
            _ => body.fragments.push(part),
        }
    }
    for part in &body.fragments {
        if let Fragment::Link { action: InlineAction::Open(url), .. } = part {
            seen.insert(url);
        }
    }
    for (token, link) in supplied {
        if link.kind == CommentLinkKind::Regular && seen.insert(&link.url) {
            let label = link.title.as_ref().unwrap_or(token).clone();
            body.additional_links
                .push((label, InlineAction::Open(link.url.clone())));
        }
    }
    body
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

pub fn unicode_math(input: &str) -> String {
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

pub fn timestamp(seconds: u64) -> String {
    posted_time(seconds).map_or_else(String::new, |time| time.format("%Y-%m-%d %H:%M").to_string())
}

pub fn timestamp_label(seconds: u64) -> String {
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
}
