//! Result grid state, cell formatting, column sizing, and navigation.

use std::borrow::Cow;
use std::fmt::Write as _;

use datagear::{StatementResult, Value};
use datapack::session::RunOutcome;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub use crate::message::GridMsg;
use crate::vim::registers::RegisterKind;

const MIN_COL_WIDTH: u16 = 3;
const MAX_COL_WIDTH: u16 = 40;

/// Directional and jump motions within the active result tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GridMotion {
    Up,
    Down,
    Left,
    Right,
    PageUp(usize),
    PageDown(usize),
    HalfPageUp,
    HalfPageDown,
    FirstRow,
    LastRow,
    FirstCol,
    LastCol,
}

/// A single statement's result set with precomputed column widths and scroll state.
#[derive(Clone, PartialEq, Debug)]
pub struct ResultTab {
    pub title: String,
    pub result: StatementResult,
    pub widths: Vec<u16>,
    /// Active cell position as `(row, col)`.
    pub cursor: (usize, usize),
    /// Top-left visible offset as `(row_offset, col_offset)`.
    pub scroll: (usize, usize),
    /// Anchor `(row, col)` of an active visual cell-block selection, if any.
    pub visual_anchor: Option<(usize, usize)>,
}

impl ResultTab {
    /// Returns a human-readable summary of the result (row count, affected rows, or truncation).
    #[must_use]
    pub fn summary(&self) -> String {
        if self.result.columns.is_empty() {
            return match self.result.rows_affected {
                Some(1) => "1 row affected".into(),
                Some(n) => format!("{} rows affected", format_count(n)),
                None => "OK".into(),
            };
        }
        let shown = self.result.rows.len() as u64;
        let s = format_count(shown);
        match (self.result.truncated, self.result.total_rows) {
            (true, Some(t)) => format!("{s} of {} rows (truncated)", format_count(t)),
            (true, None) => format!("{s} rows (truncated)"),
            (false, _) if shown == 1 => "1 row".into(),
            (false, _) => format!("{s} rows"),
        }
    }

    /// Adjusts `scroll` so `cursor` stays visible within `viewport_rows` and `viewport_width`.
    pub fn ensure_visible(&mut self, viewport_rows: usize, viewport_width: usize) {
        if viewport_rows > 0 {
            let r = self.cursor.0;
            self.scroll.0 = self
                .scroll
                .0
                .clamp((r + 1).saturating_sub(viewport_rows), r);
        }
        if self.cursor.1 < self.scroll.1 {
            self.scroll.1 = self.cursor.1;
        } else if viewport_width > 0 {
            let span = |c| usize::from(self.widths.get(c).copied().unwrap_or(MIN_COL_WIDTH)) + 1;
            let mut used: usize = (self.scroll.1..=self.cursor.1).map(span).sum();
            while self.scroll.1 < self.cursor.1 && used > viewport_width {
                used = used.saturating_sub(span(self.scroll.1));
                self.scroll.1 += 1;
            }
        }
    }

    fn apply_motion(&mut self, motion: GridMotion) {
        let mr = self.result.rows.len().saturating_sub(1);
        let mc = self.result.columns.len().saturating_sub(1);
        let (r, c) = &mut self.cursor;
        match motion {
            GridMotion::Up => *r = r.saturating_sub(1),
            GridMotion::Down => *r = r.saturating_add(1).min(mr),
            GridMotion::Left => *c = c.saturating_sub(1),
            GridMotion::Right => *c = c.saturating_add(1).min(mc),
            GridMotion::PageUp(n) => *r = r.saturating_sub(n),
            GridMotion::PageDown(n) => *r = r.saturating_add(n).min(mr),
            GridMotion::HalfPageUp => *r = r.saturating_sub(10),
            GridMotion::HalfPageDown => *r = r.saturating_add(10).min(mr),
            GridMotion::FirstRow => *r = 0,
            GridMotion::LastRow => *r = mr,
            GridMotion::FirstCol => *c = 0,
            GridMotion::LastCol => *c = mc,
        }
        self.ensure_visible(20, 80);
    }
}

/// Result grid pane state holding one tab per executed statement result.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct GridState {
    pub results: Vec<ResultTab>,
    pub active: usize,
    pub error: Option<String>,
}

impl GridState {
    /// Replaces all result tabs from `outcome`, resetting `active` to `0` and clearing `error`.
    pub fn set_results(&mut self, outcome: RunOutcome) {
        (self.error, self.active) = (None, 0);
        let stmts = outcome.statements;
        self.results = outcome
            .results
            .into_iter()
            .enumerate()
            .map(|(i, result)| {
                let kw = stmts.get(i).and_then(|s| first_keyword(&s.sql));
                let title = format!("{}: {}", i + 1, kw.as_deref().unwrap_or("RESULT"));
                let widths = column_widths(&result);
                ResultTab {
                    title,
                    result,
                    widths,
                    cursor: (0, 0),
                    scroll: (0, 0),
                    visual_anchor: None,
                }
            })
            .collect();
    }

    /// Returns the currently active [`ResultTab`], if any.
    #[must_use]
    pub fn active_tab(&self) -> Option<&ResultTab> {
        self.results.get(self.active)
    }

    /// Returns a mutable reference to the currently active [`ResultTab`], if any.
    pub fn active_tab_mut(&mut self) -> Option<&mut ResultTab> {
        self.results.get_mut(self.active)
    }

    /// Extracts the active cell's formatted text as a charwise yank payload.
    #[must_use]
    pub fn yank_cell(&self) -> Option<(String, RegisterKind)> {
        let tab = self.active_tab()?;
        let val = tab.result.rows.get(tab.cursor.0)?.get(tab.cursor.1)?;
        Some((raw_cell(val).into_owned(), RegisterKind::Charwise))
    }

    /// Extracts the active row as tab-separated values with a trailing newline (linewise).
    #[must_use]
    pub fn yank_row(&self) -> Option<(String, RegisterKind)> {
        let tab = self.active_tab()?;
        let row = tab.result.rows.get(tab.cursor.0)?;
        let mut line = row.iter().map(raw_cell).collect::<Vec<_>>().join("\t");
        line.push('\n');
        Some((line, RegisterKind::Linewise))
    }

    /// Extracts the active visual cell block (blockwise) and clears `visual_anchor`.
    pub fn yank_selection(&mut self) -> Option<(String, RegisterKind)> {
        let tab = self.active_tab_mut()?;
        let anchor = tab.visual_anchor.take()?;
        let (r0, r1) = (anchor.0.min(tab.cursor.0), anchor.0.max(tab.cursor.0));
        let (c0, c1) = (anchor.1.min(tab.cursor.1), anchor.1.max(tab.cursor.1));
        let rows: Vec<String> = (r0..=r1)
            .filter_map(|r| tab.result.rows.get(r))
            .map(|row| {
                (c0..=c1)
                    .filter_map(|c| row.get(c).map(raw_cell))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect();
        (!rows.is_empty()).then(|| (rows.join("\n"), RegisterKind::Blockwise))
    }

    /// Returns row indices in the active tab containing `pattern_lower` (case-insensitive).
    #[must_use]
    pub fn matching_rows(&self, pattern_lower: &str) -> Vec<usize> {
        if pattern_lower.is_empty() {
            return Vec::new();
        }
        let Some(tab) = self.active_tab() else {
            return Vec::new();
        };
        tab.result
            .rows
            .iter()
            .enumerate()
            .filter_map(|(idx, row)| {
                row.iter()
                    .any(|v| raw_cell(v).to_lowercase().contains(pattern_lower))
                    .then_some(idx)
            })
            .collect()
    }

    /// Moves the active tab's cursor row to `row` (clamped) and updates scroll visibility.
    pub fn jump_to_row(&mut self, row: usize) {
        if let Some(tab) = self.active_tab_mut() {
            let max_r = tab.result.rows.len().saturating_sub(1);
            tab.cursor.0 = row.min(max_r);
            tab.ensure_visible(20, 80);
        }
    }

    /// Applies a grid navigation or tab-switching message.
    pub fn apply(&mut self, msg: GridMsg) {
        let len = self.results.len();
        match msg {
            GridMsg::Move(m) => {
                if let Some(t) = self.results.get_mut(self.active) {
                    t.apply_motion(m);
                }
            }
            GridMsg::NextTab if len > 0 => self.active = (self.active + 1) % len,
            GridMsg::PrevTab if len > 0 => {
                self.active = self.active.checked_sub(1).unwrap_or(len - 1);
            }
            GridMsg::SelectTab(i) if len > 0 => self.active = i.min(len - 1),
            GridMsg::SelectLastTab if len > 0 => self.active = len - 1,
            GridMsg::ToggleVisual => {
                if let Some(t) = self.results.get_mut(self.active) {
                    t.visual_anchor = if t.visual_anchor.is_some() {
                        None
                    } else {
                        Some(t.cursor)
                    };
                }
            }
            _ => {}
        }
    }
}

/// Formats `v` within at most `width` terminal columns, cutting at a grapheme boundary with `…`.
#[must_use]
pub fn cell_text(v: &Value, width: u16) -> String {
    let max_w = usize::from(width);
    if max_w == 0 {
        return String::new();
    }
    let raw = raw_cell(v);
    let (mut total, mut cut) = (0, 0);
    for (idx, g) in raw.grapheme_indices(true) {
        let gw = g.width();
        if total + gw > max_w {
            return format!("{}…", &raw[..cut]);
        }
        total += gw;
        if total < max_w {
            cut = idx + g.len();
        }
    }
    raw.into_owned()
}

/// Computes display column widths for `r` from headers and the first 200 rows, clamped to `3..=40`.
#[must_use]
pub fn column_widths(r: &StatementResult) -> Vec<u16> {
    let cap = usize::from(MAX_COL_WIDTH);
    let sample = &r.rows[..r.rows.len().min(200)];
    r.columns
        .iter()
        .enumerate()
        .map(|(c, col)| {
            let mut w = capped_width(&col.name, cap);
            for row in sample {
                if let Some(val) = (w < cap).then(|| row.get(c)).flatten() {
                    w = w.max(capped_width(&raw_cell(val), cap));
                }
            }
            let clamped = w.clamp(usize::from(MIN_COL_WIDTH), cap);
            u16::try_from(clamped).unwrap_or(MAX_COL_WIDTH)
        })
        .collect()
}

fn capped_width(s: &str, cap: usize) -> usize {
    let mut w = 0;
    for g in s.graphemes(true) {
        w += g.width();
        if w >= cap {
            return cap;
        }
    }
    w
}

fn raw_cell(v: &Value) -> Cow<'_, str> {
    match v {
        Value::Null => Cow::Borrowed("NULL"),
        Value::Text(s) => Cow::Borrowed(s),
        Value::Other { text: Some(t), .. } => Cow::Borrowed(t),
        Value::Bytes(bs) => {
            let mut out = String::from("\\x");
            for b in bs.iter().take(16) {
                let _ = write!(out, "{b:02x}");
            }
            if bs.len() > 16 {
                out.push('…');
            }
            Cow::Owned(out)
        }
        other => Cow::Owned(other.to_string()),
    }
}

fn first_keyword(sql: &str) -> Option<String> {
    let tok = sql.split_whitespace().next()?.trim_start_matches('(');
    let end = tok
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(tok.len());
    (end > 0).then(|| tok[..end].to_ascii_uppercase())
}

fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
