use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    num::NonZeroU64,
};

use chrono::{DateTime, Datelike, Local, NaiveDateTime};
use url::Url;

use crate::content_links;

pub(super) fn comment_links<'a>(
    message: &'a str,
    supplied: &BTreeMap<String, String>,
) -> (Cow<'a, str>, Vec<(String, Url)>) {
    let supplied: Vec<_> = supplied
        .iter()
        .filter_map(|(label, url)| Some((label.as_str(), content_links::parse(url)?)))
        .collect();
    let mut links = Vec::new();
    let mut seen = HashSet::new();
    let mut body = String::new();
    let mut consumed = 0;
    for (range, url) in content_links::in_comment(message) {
        let raw = &message[range.clone()];
        body.push_str(message[consumed..range.start].trim_end_matches([' ', '\t']));
        consumed = range.end;
        if seen.insert(url.clone()) {
            let label = supplied
                .iter()
                .find(|(_, target)| target == &url)
                .map_or_else(|| link_label(raw), |(label, _)| link_label(label));
            links.push((label, url));
        }
    }
    let text = if consumed == 0 {
        Cow::Borrowed(message)
    } else {
        body.push_str(&message[consumed..]);
        Cow::Owned(body.trim().to_owned())
    };
    for (label, url) in supplied {
        if seen.insert(url.clone()) {
            links.push((link_label(label), url));
        }
    }
    (text, links)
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
            && delimiters
                .get(index + 1)
                .is_some_and(|&(_, next)| next == leftover);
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
            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "log" | "ln" | "exp" | "lim"
            | "min" | "max" | "det" | "gcd" => {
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
                    let Some(open) = remaining.chars().next().filter(|&c| matches!(c, '{' | '['))
                    else {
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
        "limits" | "nolimits" | "displaystyle" | "textstyle" | "scriptstyle"
        | "scriptscriptstyle" => "",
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
        let Some(rest) = tagged_name(remaining, mentions, |ch| ch.is_whitespace() || ch == '@')
        else {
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
    posted_time(seconds).map_or_else(String::new, |time| {
        time.format("%Y-%m-%d %H:%M").to_string()
    })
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

    #[test]
    fn comment_links_replace_bare_urls_and_keep_the_surrounding_text() {
        let url = "https://b23.tv/cm-cmt-1-1Swr5ybn5G5";
        let supplied = BTreeMap::from([
            ("相关视频".into(), url.into()),
            ("另一个标题".into(), url.into()),
        ]);
        let message = format!("首曝 {url}，预告见 b23.tv/cm-cmt-1-1Swr5ybn5G5。");
        let (body, links) = comment_links(&message, &supplied);
        assert_eq!(body, "首曝，预告见。");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].1.as_str(), url);
    }

    #[test]
    fn comment_links_include_recognized_app_urls_from_messages_and_the_api() {
        let raw = "bilibili://video/123?p=2&t=37";
        let message = format!("预告见 {raw}。bilibili://unsupported/123");
        let supplied = BTreeMap::from([
            ("预告".into(), raw.into()),
            ("作者".into(), "bilibili://space/456".into()),
            ("忽略".into(), "other://example.org/".into()),
        ]);
        let (body, links) = comment_links(&message, &supplied);
        assert_eq!(body, "预告见。bilibili://unsupported/123");
        assert_eq!(
            links
                .iter()
                .map(|(label, url)| (label.as_str(), url.as_str()))
                .collect::<Vec<_>>(),
            [("预告", raw), ("作者", "bilibili://space/456")]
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
        assert_eq!(
            unicode_math(r"原样 $\frac{1}{2$ 和 $"),
            r"原样 $\frac{1}{2$ 和 $"
        );
        assert_eq!(unicode_math(r"$x^2$ 与 \$x$"), r"x² 与 \$x$");
        assert_eq!(unicode_math(r"$x^2$$y_2$ / $$1+2$$$z^3$"), "x²y₂ / 1+2z³");
        assert_eq!(unicode_math("$5、$10、$20"), "$5、$10、$20");
    }

    #[test]
    fn mentions_require_actual_names_and_a_nonempty_body() {
        let uid = NonZeroU64::new(1).unwrap();
        let mentions = BTreeMap::from([
            ("小明".into(), uid),
            ("小明 同学".into(), uid),
            ("Alice".into(), uid),
        ]);
        assert!(only_mentions(" @小明 同学 @Alice\n", &mentions));
        assert!(only_mentions("回复 @小明 同学： @Alice@小明", &mentions));
        assert!(!only_mentions("回复 @小明:", &mentions));
        assert!(!only_mentions("@小明 后续文字", &mentions));
        assert!(!only_mentions("@Alice@example.com", &mentions));
        assert!(!only_mentions("@Alice2", &mentions));
        assert!(!only_mentions("@普通文本", &mentions));
    }
}
