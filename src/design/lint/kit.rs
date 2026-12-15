//! A page can combine controls with ordinary GPUI layout. Catch the paths
//! that recreate kit controls or leave the kit's layout decisions to a page.
use proc_macro2::{TokenStream, TokenTree};
use syn::{
    Expr,
    visit::{self, Visit},
};

pub(super) fn rules(path: &str, file: &syn::File, last: usize) -> Vec<&'static str> {
    if !path.starts_with("src/gui/") {
        return Vec::new();
    }
    let mut scan = Kit {
        page: path.starts_with("src/gui/pages/"),
        menu: path == "src/gui/kit/menu.rs",
        last,
        found: Vec::new(),
    };
    scan.visit_file(file);
    scan.found
}

struct Kit {
    page: bool,
    menu: bool,
    last: usize,
    found: Vec<&'static str>,
}

impl Kit {
    // Imports, aliases and macro arguments can name the same control.
    fn tokens(&mut self, stream: TokenStream) {
        for token in stream {
            match token {
                TokenTree::Group(group) => self.tokens(group.stream()),
                TokenTree::Ident(name) => self.visit_ident(&name),
                TokenTree::Literal(literal) => {
                    if let Ok(words) =
                        syn::parse2::<syn::LitStr>(TokenTree::Literal(literal).into())
                    {
                        self.visit_lit_str(&words);
                    }
                }
                TokenTree::Punct(_) => {}
            }
        }
    }
}

fn called(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Path(path) if path.path.segments.last().is_some_and(|s| s.ident == name))
}

fn button(mut expr: &Expr) -> bool {
    while let Expr::MethodCall(call) = expr {
        expr = &call.receiver;
    }
    matches!(expr, Expr::Call(call) if button_constructor(call))
}

fn button_constructor(call: &syn::ExprCall) -> bool {
    let Expr::Path(path) = &*call.func else {
        return false;
    };
    path.path
        .segments
        .iter()
        .rev()
        .nth(1)
        .is_some_and(|s| s.ident == "Button")
}

// Check the label itself. A separate status line can also say “Copied”.
fn copy_feedback(label: &Expr) -> bool {
    let Expr::If(choice) = label else {
        return false;
    };
    let copied = |block: &syn::Block| {
        let Some(syn::Stmt::Expr(expr, None)) = block.stmts.last() else {
            return false;
        };
        let mut expr = expr;
        if let Expr::MethodCall(call) = expr
            && call.args.is_empty()
            && (call.method == "to_owned" || call.method == "to_string" || call.method == "into")
        {
            expr = &call.receiver;
        }
        let Expr::Lit(value) = expr else {
            return false;
        };
        matches!(&value.lit, syn::Lit::Str(words) if words.value() == "Copied")
    };
    copied(&choice.then_branch)
        || choice
            .else_branch
            .as_ref()
            .is_some_and(|(_, other)| matches!(&**other, Expr::Block(b) if copied(&b.block)))
}

// Inspect a whole chain once. Mixed toolbars, fields and status rows can
// wrap too. Only a row built solely from buttons belongs in button::line.
fn button_row(mut expr: &Expr) -> bool {
    let mut buttons = 0;
    let mut wraps = false;
    while let Expr::MethodCall(call) = expr {
        match call.method.to_string().as_str() {
            "child" if call.args.first().is_some_and(button) => buttons += 1,
            "child" | "children" | "when" | "when_some" => return false,
            "flex_wrap" => wraps = true,
            _ => {}
        }
        expr = &call.receiver;
    }
    buttons > 1 && (wraps || matches!(expr, Expr::Call(call) if called(&call.func, "wrapping_row")))
}

impl<'ast> Visit<'ast> for Kit {
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}

    fn visit_ident(&mut self, name: &'ast syn::Ident) {
        if name.span().start().line > self.last {
            return;
        }
        if self.page && (name == "gpui_component" || name == "gpui_base") {
            self.found.push("page-widget");
        }
        if !self.menu && name == "EXPAND" {
            self.found.push("more-menu");
        }
    }

    fn visit_lit_str(&mut self, words: &'ast syn::LitStr) {
        if !self.menu && words.span().start().line <= self.last {
            let text = words.value();
            if text.starts_with("More actions for ") || text == crate::design::icons::EXPAND {
                self.found.push("more-menu");
            }
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.visit_path(&mac.path);
        self.tokens(mac.tokens.clone());
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        use syn::spanned::Spanned;
        let in_scope = call.span().start().line <= self.last;
        if in_scope && button_constructor(call) && call.args.last().is_some_and(copy_feedback) {
            self.found.push("copy-feedback");
        }
        if in_scope && self.page {
            let text = call.args.get(2).and_then(|arg| match arg {
                Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(text),
                    ..
                }) => Some(text.value()),
                Expr::Macro(mac) if mac.mac.path.is_ident("format") => {
                    mac.mac.tokens.clone().into_iter().next().and_then(|token| {
                        syn::parse2::<syn::LitStr>(token.into())
                            .ok()
                            .map(|text| text.value())
                    })
                }
                _ => None,
            });
            if (called(&call.func, "empty_state") && text.as_deref() == Some(""))
                || (called(&call.func, "text")
                    && call.args.first().is_some_and(|role| called(role, "Title"))
                    && text.is_some_and(|words| words.starts_with("No ")))
            {
                self.found.push("empty-state");
            }
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        let Expr::MethodCall(first) = expr else {
            return visit::visit_expr(self, expr);
        };
        if !self.page || first.method.span().start().line > self.last {
            return visit::visit_expr(self, expr);
        }
        if button_row(expr) {
            self.found.push("button-row");
        }
        let mut current = expr;
        while let Expr::MethodCall(call) = current {
            if call.method == "mt"
                && call.args.first().is_some_and(|arg| called(arg, "LINE_GAP"))
                && matches!(&*call.receiver, Expr::Call(rule) if called(&rule.func, "rule"))
            {
                self.found.push("page-header");
            }
            for arg in &call.args {
                self.visit_expr(arg);
            }
            if let Some(types) = &call.turbofish {
                self.visit_angle_bracketed_generic_arguments(types);
            }
            current = &call.receiver;
        }
        self.visit_expr(current);
    }
}
