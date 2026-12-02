//! Translation of Cisco's underscore boundary into a Rust regex.

use std::convert::Infallible;
use std::fmt::Display;

use regex_syntax::ast::{self, Ast, LiteralKind, Visitor};

pub(crate) fn translate(pattern: &str) -> Result<String, String> {
    let ast = ast::parse::Parser::new()
        .parse(pattern)
        .map_err(|e| format!("invalid pattern: {e}"))?;
    let translation = Translation {
        pattern,
        output: String::with_capacity(pattern.len()),
        copied: 0,
    };
    Ok(ast::visit(&ast, translation).unwrap())
}

pub(crate) fn diagnostic(patterns: &[String], error: impl Display) -> String {
    format!("invalid pattern:\n{}\nerror: {error}", patterns.join("\n"))
}

struct Translation<'a> {
    pattern: &'a str,
    output: String,
    copied: usize,
}

impl Visitor for Translation<'_> {
    type Output = String;
    type Err = Infallible;

    fn visit_pre(&mut self, ast: &Ast) -> Result<(), Infallible> {
        // Class members have their own AST nodes, and escaped underscores
        // have a different literal kind. Neither is a Cisco boundary.
        if let Ast::Literal(literal) = ast
            && literal.c == '_'
            && literal.kind == LiteralKind::Verbatim
        {
            self.output
                .push_str(&self.pattern[self.copied..literal.span.start.offset]);
            // Spell out the space so it stays literal under (?x).
            self.output.push_str(r"(?:^|$|[\x20,{}()])");
            self.copied = literal.span.end.offset;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<String, Infallible> {
        self.output.push_str(&self.pattern[self.copied..]);
        Ok(self.output)
    }
}
