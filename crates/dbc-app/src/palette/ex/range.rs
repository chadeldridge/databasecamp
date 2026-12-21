//! Parsing and resolution of ex line addresses and ranges.

use std::ops::RangeInclusive;

use super::ExError;

/// A single ex line address prior to resolution against a buffer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Addr {
    /// 1-based line number (`0` is valid only as a `:m`/`:t` destination).
    Line(usize),
    /// Current cursor line (`.`).
    Current,
    /// Last logical line (`$`).
    Last,
    /// Start of the most recent visual selection (`'<`).
    MarkStart,
    /// End of the most recent visual selection (`'>`).
    MarkEnd,
    /// Relative line offset applied to another address (for example `.+1`, `$-2`).
    Offset(Box<Addr>, isize),
}

/// A parsed ex range specification.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RangeSpec {
    One(Addr),
    Two(Addr, Addr),
    Whole,
}

/// A resolved 0-based inclusive line range within a buffer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LineRange {
    pub start: usize,
    pub end: usize,
}

/// Buffer and selection context used to resolve ex addresses.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ExCtx {
    pub cursor_line: usize,
    pub len_lines: usize,
    pub visual: Option<RangeInclusive<usize>>,
}

/// Parses an optional leading ex range from `input`, returning `(range, rest)`.
///
/// # Errors
/// Returns [`ExError::InvalidRange`] on malformed marks, dangling separators, or overflow.
pub fn parse_range(input: &str) -> Result<(Option<RangeSpec>, &str), ExError> {
    let s = input.trim_start();
    if let Some(rest) = s.strip_prefix('%') {
        return Ok((Some(RangeSpec::Whole), rest));
    }
    let Some((first, after_first)) = parse_addr(s)? else {
        return Ok((None, input));
    };
    if let Some(after_sep) = after_first
        .strip_prefix(',')
        .or_else(|| after_first.strip_prefix(';'))
    {
        let (second, rest) = parse_addr(after_sep)?.ok_or(ExError::InvalidRange)?;
        Ok((Some(RangeSpec::Two(first, second)), rest))
    } else {
        Ok((Some(RangeSpec::One(first)), after_first))
    }
}

/// Parses a single ex address from the start of `input`.
///
/// # Errors
/// Returns [`ExError::InvalidRange`] for unknown marks or overflowing numbers/offsets.
pub fn parse_addr(input: &str) -> Result<Option<(Addr, &str)>, ExError> {
    let mut chars = input.char_indices();
    let Some((_, first)) = chars.next() else {
        return Ok(None);
    };
    let (mut addr, mut rest) = match first {
        '.' => (Addr::Current, &input[1..]),
        '$' => (Addr::Last, &input[1..]),
        '\'' => {
            let Some((_, mark)) = chars.next() else {
                return Err(ExError::InvalidRange);
            };
            let a = match mark {
                '<' => Addr::MarkStart,
                '>' => Addr::MarkEnd,
                _ => return Err(ExError::InvalidRange),
            };
            (a, &input[1 + mark.len_utf8()..])
        }
        '0'..='9' => {
            let end = input
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(input.len());
            let line = input[..end]
                .parse::<usize>()
                .map_err(|_| ExError::InvalidRange)?;
            (Addr::Line(line), &input[end..])
        }
        '+' | '-' => (Addr::Current, input),
        _ => return Ok(None),
    };
    while let Some(sign) = rest.chars().next().filter(|&c| c == '+' || c == '-') {
        let after_sign = &rest[1..];
        let end = after_sign
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after_sign.len());
        let mag = if end == 0 {
            1_isize
        } else {
            after_sign[..end]
                .parse::<isize>()
                .map_err(|_| ExError::InvalidRange)?
        };
        let delta = if sign == '-' {
            mag.checked_neg().ok_or(ExError::InvalidRange)?
        } else {
            mag
        };
        addr = Addr::Offset(Box::new(addr), delta);
        rest = &after_sign[end..];
    }
    Ok(Some((addr, rest)))
}

/// Resolves an optional [`RangeSpec`] against `ctx`; backwards ranges swap silently.
///
/// # Errors
/// Returns [`ExError::InvalidRange`], [`ExError::NoVisual`], or [`ExError::PastEnd`].
pub fn resolve(
    range: Option<&RangeSpec>,
    default: LineRange,
    ctx: &ExCtx,
) -> Result<LineRange, ExError> {
    resolve_with_note(range, default, ctx).map(|(r, _)| r)
}

/// Resolves an optional [`RangeSpec`] and reports whether endpoints were swapped.
///
/// # Errors
/// Returns [`ExError::InvalidRange`], [`ExError::NoVisual`], or [`ExError::PastEnd`].
pub fn resolve_with_note(
    range: Option<&RangeSpec>,
    default: LineRange,
    ctx: &ExCtx,
) -> Result<(LineRange, bool), ExError> {
    if ctx.len_lines == 0 {
        return Err(ExError::InvalidRange);
    }
    match range {
        None => {
            if default.start > default.end || default.end >= ctx.len_lines {
                return Err(ExError::PastEnd(default.end + 1, ctx.len_lines));
            }
            Ok((default, false))
        }
        Some(RangeSpec::Whole) => Ok((
            LineRange {
                start: 0,
                end: ctx.len_lines - 1,
            },
            false,
        )),
        Some(RangeSpec::One(addr)) => {
            let line = resolve_line(addr, ctx)?;
            Ok((
                LineRange {
                    start: line,
                    end: line,
                },
                false,
            ))
        }
        Some(RangeSpec::Two(a, b)) => {
            let (start, end) = (resolve_line(a, ctx)?, resolve_line(b, ctx)?);
            if start > end {
                Ok((
                    LineRange {
                        start: end,
                        end: start,
                    },
                    true,
                ))
            } else {
                Ok((LineRange { start, end }, false))
            }
        }
    }
}

/// Resolves a `:m`/`:t` destination to a 0-based insertion slot in `0..=ctx.len_lines`.
///
/// # Errors
/// Returns [`ExError::InvalidRange`], [`ExError::NoVisual`], or [`ExError::PastEnd`].
pub fn resolve_dest(addr: &Addr, ctx: &ExCtx) -> Result<usize, ExError> {
    let one_based = resolve_addr_1based(addr, ctx)?;
    if one_based < 0 {
        return Err(ExError::InvalidRange);
    }
    let line = usize::try_from(one_based).map_err(|_| ExError::InvalidRange)?;
    if line > ctx.len_lines {
        return Err(ExError::PastEnd(line, ctx.len_lines));
    }
    Ok(line)
}

fn resolve_line(addr: &Addr, ctx: &ExCtx) -> Result<usize, ExError> {
    let one_based = resolve_addr_1based(addr, ctx)?;
    if one_based <= 0 {
        return Err(ExError::InvalidRange);
    }
    let line = usize::try_from(one_based).map_err(|_| ExError::InvalidRange)?;
    if line > ctx.len_lines {
        return Err(ExError::PastEnd(line, ctx.len_lines));
    }
    Ok(line - 1)
}

fn to_1based(idx: usize) -> Result<isize, ExError> {
    idx.checked_add(1)
        .and_then(|n| isize::try_from(n).ok())
        .ok_or(ExError::InvalidRange)
}

fn resolve_addr_1based(addr: &Addr, ctx: &ExCtx) -> Result<isize, ExError> {
    match addr {
        Addr::Line(n) => isize::try_from(*n).map_err(|_| ExError::InvalidRange),
        Addr::Current => to_1based(ctx.cursor_line),
        Addr::Last => isize::try_from(ctx.len_lines).map_err(|_| ExError::InvalidRange),
        Addr::MarkStart => to_1based(*ctx.visual.as_ref().ok_or(ExError::NoVisual)?.start()),
        Addr::MarkEnd => to_1based(*ctx.visual.as_ref().ok_or(ExError::NoVisual)?.end()),
        Addr::Offset(inner, delta) => resolve_addr_1based(inner, ctx)?
            .checked_add(*delta)
            .ok_or(ExError::InvalidRange),
    }
}
