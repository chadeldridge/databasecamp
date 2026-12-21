//! Boolean context expression AST, parser, and evaluator for key bindings.

use crate::keymap::{Context, KeymapError};
use crate::state::{Focus, OverlayKind};
use crate::vim::VimMode;

/// Parsed context expression evaluated against a [`Context`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ContextExpr {
    Ident(String),
    Eq(String, String),
    Not(Box<ContextExpr>),
    And(Box<ContextExpr>, Box<ContextExpr>),
    Or(Box<ContextExpr>, Box<ContextExpr>),
}

impl ContextExpr {
    /// Returns `true` when this expression holds in `ctx`.
    #[must_use]
    pub fn matches(&self, ctx: &Context) -> bool {
        match self {
            Self::Ident(name) => match name.as_str() {
                "true" => true,
                "editor" => ctx.overlay == OverlayKind::None && ctx.focus == Focus::Editor,
                "grid" => ctx.overlay == OverlayKind::None && ctx.focus == Focus::Grid,
                "tree" => ctx.overlay == OverlayKind::None && ctx.focus == Focus::Schema,
                "connections" => {
                    ctx.overlay == OverlayKind::None && ctx.focus == Focus::Connections
                }
                "confirm" => ctx.overlay == OverlayKind::Confirm,
                "run_choice" => ctx.overlay == OverlayKind::RunChoice,
                "palette" => ctx.overlay == OverlayKind::Palette,
                "substitute_confirm" => ctx.overlay == OverlayKind::SubstituteConfirm,
                "info" => ctx.overlay == OverlayKind::Info,
                "connected" => ctx.connected,
                _ => false,
            },
            Self::Eq(k, v) if k == "vim_mode" => match v.as_str() {
                "normal" => ctx.vim == Some(VimMode::Normal),
                "insert" => ctx.vim == Some(VimMode::Insert),
                "visual" => matches!(ctx.vim, Some(VimMode::Visual(_))),
                "replace" => ctx.vim == Some(VimMode::Replace),
                "operator" => ctx.vim == Some(VimMode::OperatorPending),
                "off" => ctx.vim.is_none(),
                _ => false,
            },
            Self::Eq(..) => false,
            Self::Not(e) => !e.matches(ctx),
            Self::And(a, b) => a.matches(ctx) && b.matches(ctx),
            Self::Or(a, b) => a.matches(ctx) || b.matches(ctx),
        }
    }
}

/// Parses a context expression (`||`, `&&`, `!`, parentheses, `ident`, `ident ==|!= value`).
///
/// # Errors
///
/// Returns [`KeymapError::At`] on syntax errors, unknown identifiers, or invalid mode names.
pub fn parse_context(src: &str) -> Result<ContextExpr, KeymapError> {
    let mut p = Parser { src, pos: 0 };
    let expr = p.parse_or()?;
    p.skip_ws();
    if p.pos < p.src.len() {
        return Err(p.err(format!("unexpected `{}`", &p.src[p.pos..])));
    }
    Ok(expr)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn err(&self, msg: impl Into<String>) -> KeymapError {
        KeymapError::at("<context>", 1, self.pos + 1, msg)
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.src[self.pos..].chars().next() {
            if c.is_ascii_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, tok: &str) -> bool {
        self.skip_ws();
        if self.src[self.pos..].starts_with(tok) {
            self.pos += tok.len();
            true
        } else {
            false
        }
    }

    fn ident(&mut self) -> Result<String, KeymapError> {
        self.skip_ws();
        let start = self.pos;
        while let Some(c) = self.src[self.pos..].chars().next() {
            if c.is_ascii_alphanumeric() || c == '_' {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(self.err("expected identifier"));
        }
        Ok(self.src[start..self.pos].to_owned())
    }

    fn parse_or(&mut self) -> Result<ContextExpr, KeymapError> {
        let mut lhs = self.parse_and()?;
        while self.eat("||") {
            lhs = ContextExpr::Or(Box::new(lhs), Box::new(self.parse_and()?));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<ContextExpr, KeymapError> {
        let mut lhs = self.parse_unary()?;
        while self.eat("&&") {
            lhs = ContextExpr::And(Box::new(lhs), Box::new(self.parse_unary()?));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<ContextExpr, KeymapError> {
        if self.eat("(") {
            let e = self.parse_or()?;
            if !self.eat(")") {
                return Err(self.err("expected `)`"));
            }
            return Ok(e);
        }
        if self.eat("!") {
            return Ok(ContextExpr::Not(Box::new(self.parse_unary()?)));
        }
        let name = self.ident()?;
        let eq = if self.eat("==") {
            Some(true)
        } else if self.eat("!=") {
            Some(false)
        } else {
            None
        };
        if let Some(positive) = eq {
            if name != "vim_mode" {
                return Err(self.err(format!("unknown comparison field `{name}`")));
            }
            let val = self.ident()?;
            if !matches!(
                val.as_str(),
                "normal" | "insert" | "visual" | "replace" | "operator" | "off"
            ) {
                return Err(self.err(format!("invalid vim_mode `{val}`")));
            }
            let expr = ContextExpr::Eq(name, val);
            return Ok(if positive {
                expr
            } else {
                ContextExpr::Not(Box::new(expr))
            });
        }
        if !matches!(
            name.as_str(),
            "true"
                | "editor"
                | "grid"
                | "tree"
                | "connections"
                | "palette"
                | "confirm"
                | "run_choice"
                | "info"
                | "connected"
        ) {
            return Err(self.err(format!("unknown context identifier `{name}`")));
        }
        Ok(ContextExpr::Ident(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vim::VisualKind;

    fn ctx(focus: Focus, overlay: OverlayKind, vim: Option<VimMode>, connected: bool) -> Context {
        Context {
            focus,
            overlay,
            vim,
            connected,
        }
    }

    #[test]
    fn evaluates_precedence_negation_and_parens() {
        let e = parse_context("editor && vim_mode == normal || !grid")
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(e.matches(&ctx(
            Focus::Editor,
            OverlayKind::None,
            Some(VimMode::Normal),
            false
        )));
        assert!(e.matches(&ctx(Focus::Schema, OverlayKind::None, None, false)));
        assert!(!e.matches(&ctx(Focus::Grid, OverlayKind::None, None, false)));

        let g = parse_context("(connections || tree) && vim_mode != off")
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(g.matches(&ctx(
            Focus::Connections,
            OverlayKind::None,
            Some(VimMode::Normal),
            false
        )));
        assert!(!g.matches(&ctx(Focus::Connections, OverlayKind::None, None, false)));
        assert!(!g.matches(&ctx(
            Focus::Schema,
            OverlayKind::Confirm,
            Some(VimMode::Normal),
            false
        )));
    }

    #[test]
    fn evaluates_identifiers_and_vim_modes() {
        for (expr, want) in [
            ("true", true),
            ("connected", true),
            ("editor", true),
            ("confirm", false),
            ("run_choice", false),
            ("palette", false),
            ("vim_mode == visual", true),
            ("vim_mode == off", false),
        ] {
            let parsed = parse_context(expr).unwrap_or_else(|e| panic!("{expr}: {e}"));
            let c = ctx(
                Focus::Editor,
                OverlayKind::None,
                Some(VimMode::Visual(VisualKind::Char)),
                true,
            );
            assert_eq!(parsed.matches(&c), want, "{expr}");
        }
        let pal = parse_context("palette").unwrap_or_else(|e| panic!("{e}"));
        assert!(pal.matches(&ctx(Focus::Editor, OverlayKind::Palette, None, false)));
        assert!(!pal.matches(&ctx(Focus::Editor, OverlayKind::None, None, false)));
    }

    #[test]
    fn rejects_invalid_syntax_idents_and_modes() {
        for bad in [
            "",
            "editor &&",
            "(editor",
            "bogus",
            "vim_mode == bogus",
            "editor == normal",
        ] {
            assert!(parse_context(bad).is_err(), "{bad:?} should fail");
        }
    }
}
