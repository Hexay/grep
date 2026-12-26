// This file is part of the uutils grep package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Rewrites the spellings of `-P` that Oniguruma rejects, or reads as plain
//! letters, to ones that it has.

/// What `\h` matches, as inclusive ranges in ascending order.
const HORIZONTAL_SPACE: &[(u32, u32)] = &[
    (0x09, 0x09),
    (0x20, 0x20),
    (0xa0, 0xa0),
    (0x1680, 0x1680),
    (0x180e, 0x180e),
    (0x2000, 0x200a),
    (0x202f, 0x202f),
    (0x205f, 0x205f),
    (0x3000, 0x3000),
];

/// What `\v` matches, as inclusive ranges in ascending order.
const VERTICAL_SPACE: &[(u32, u32)] = &[(0x0a, 0x0d), (0x85, 0x85), (0x2028, 0x2029)];

/// - `\h`, `\H`, `\v` and `\V` become classes.
/// - `\pL` and `\PL` become `\p{L}` and `\P{L}`.
/// - `\g1`, `\g{-1}`, `\g{name}`, `\k{name}` and `(?P=name)` become `\k<...>`.
/// - `(?P>name)` becomes `\g<name>`.
pub fn rewrite(pattern: &str, byte_locale: bool) -> String {
    let max = if byte_locale { 0xff } else { 0x10_ffff };
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern;
    let mut in_class = false;
    while let Some(c) = rest.chars().next() {
        let len = match c {
            '\\' => {
                if let Some((len, replacement)) = rewrite_escape(rest, in_class, max) {
                    out.push_str(&replacement);
                    rest = &rest[len..];
                    continue;
                }
                escape_len(rest)
            }
            '[' if in_class => posix_class_len(rest).unwrap_or(1),
            '[' => {
                in_class = true;
                // A `]` that comes first does not end the class.
                let start = if rest.starts_with("[^") { 2 } else { 1 };
                start + usize::from(rest[start..].starts_with(']'))
            }
            ']' => {
                in_class = false;
                1
            }
            '(' if !in_class => {
                if let Some((len, replacement)) = rewrite_group(rest) {
                    out.push_str(&replacement);
                    rest = &rest[len..];
                    continue;
                }
                if rest.starts_with("(?#") {
                    rest.find(')').map_or(rest.len(), |end| end + 1)
                } else {
                    1
                }
            }
            _ => c.len_utf8(),
        };
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    out
}

/// The length of the escape at the start of `text`. `\Q...\E` is one escape.
fn escape_len(text: &str) -> usize {
    if text.starts_with("\\Q") {
        return text.find("\\E").map_or(text.len(), |end| end + 2);
    }
    1 + text[1..].chars().next().map_or(0, char::len_utf8)
}

/// The length of the `[:name:]` at the start of `text`.
fn posix_class_len(text: &str) -> Option<usize> {
    let name = text.strip_prefix("[:")?;
    let end = name.find(|c: char| c != '^' && !c.is_ascii_alphabetic())?;
    name[end..].starts_with(":]").then_some(end + 4)
}

/// The length of the escape at the start of `text` and what to write instead.
fn rewrite_escape(text: &str, in_class: bool, max: u32) -> Option<(usize, String)> {
    let letter = text[1..].chars().next()?;
    let argument = &text[2..];
    match letter {
        'h' | 'H' => Some((2, class(HORIZONTAL_SPACE, letter == 'H', in_class, max))),
        'v' | 'V' => Some((2, class(VERTICAL_SPACE, letter == 'V', in_class, max))),
        'p' | 'P' => {
            let property = argument.chars().next().filter(char::is_ascii_alphabetic)?;
            Some((3, format!("\\{letter}{{{property}}}")))
        }
        'g' | 'k' if !in_class => {
            let (len, group) = if let Some(braced) = argument.strip_prefix('{') {
                let end = braced.find('}')?;
                (end + 2, braced[..end].trim_matches([' ', '\t']))
            } else if letter == 'g' {
                let sign = usize::from(argument.starts_with(['-', '+']));
                let digits = argument[sign..]
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(argument.len() - sign);
                (sign + digits, &argument[..sign + digits])
            } else {
                return None;
            };
            // `\g<...>` is a call in both.
            (!group.is_empty()).then(|| (2 + len, format!("\\k<{group}>")))
        }
        _ => None,
    }
}

/// The length of the `(?P=name)` or `(?P>name)` at the start of `text` and what
/// to write instead.
fn rewrite_group(text: &str) -> Option<(usize, String)> {
    let (letter, name) = if let Some(name) = text.strip_prefix("(?P=") {
        ('k', name)
    } else {
        ('g', text.strip_prefix("(?P>")?)
    };
    let end = name.find(')')?;
    Some((end + 5, format!("\\{letter}<{}>", &name[..end])))
}

/// `ranges`, or everything else if `negated`, as a class or as a part of one.
fn class(ranges: &[(u32, u32)], negated: bool, in_class: bool, max: u32) -> String {
    let mut members = String::new();
    let mut add = |first: u32, last: u32| {
        members.push_str(&format!("\\x{{{first:x}}}-\\x{{{last:x}}}"));
    };
    let mut next = 0;
    for &(first, last) in ranges.iter().filter(|range| range.1 <= max) {
        if !negated {
            add(first, last);
        } else if next < first {
            add(next, first - 1);
        }
        next = last + 1;
    }
    if negated {
        add(next, max);
    }
    if in_class {
        members
    } else {
        format!("[{members}]")
    }
}
