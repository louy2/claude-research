//! The ranking argument of the termination check: some integer value goes
//! down in every round of a loop and never below zero.
//!
//! A round of the loop is run symbolically: every variable the loop
//! assigns becomes a term over its value at the start of the round, with
//! the branches of `if` merged. Z3 is then asked whether, for all values
//! that satisfy the loop condition, a candidate value is non-negative at
//! the start and smaller at the end. The candidates come from the
//! comparisons in the loop (`a < b` suggests `b - a`) and from the integer
//! variables it assigns.
//!
//! This covers what the counter argument covers and more: a value that is
//! shifted or divided down, a step that differs between branches, a bound
//! on an expression of the counter. It also sees a counter wrap around:
//! storing in a typed variable is modelled as the cut it is, so
//! `for (u8 i = 0, i < 300, i += 1)` has no ranking and stays unproven.
//!
//! Only variables with a declared integer type are followed. An `auto`
//! variable may hold a float or a string, for which integers are the wrong
//! model, so it is treated as unknown.

use std::collections::HashMap;

use crate::ast::*;
use crate::smt::{in_range, stored, CallKind, Context, Translator};
use crate::termination::{builtin_purity, for_each_expr, for_each_stmt, show, split_and, An, Ctx, FuncRef, LoopEffects, Purity};

/// What the translation asks about the program.
struct Program<'a> {
    an: &'a mut An,
    ns: Vec<String>,
    types: HashMap<String, TypeRef>,
}

impl Program<'_> {
    /// The declared integer type of a variable, if it has one.
    fn int_type(&self, name: &str) -> Option<BuiltinType> {
        let b = self.an.builtin_of(&self.ns, self.types.get(name)?)?;
        (b.is_unsigned() || b.is_signed() || matches!(b, BuiltinType::Bool | BuiltinType::Char | BuiltinType::Char16)).then_some(b)
    }
}

impl Context for Program<'_> {
    fn call(&mut self, name: &[String]) -> CallKind {
        let purity = match self.an.resolve_func(&self.ns, name) {
            FuncRef::User(f) => self.an.purity(f),
            FuncRef::Builtin(b) => builtin_purity(&b),
            FuncRef::Unknown => Purity::Unknown,
        };
        match purity {
            Purity::Pure => CallKind::Pure,
            Purity::Reads => CallKind::Reads,
            Purity::Unknown => CallKind::Unknown,
        }
    }

    fn constant(&mut self, _path: &[String]) -> Option<i128> {
        None
    }

    fn type_of(&mut self, name: &str) -> Option<BuiltinType> {
        self.int_type(name)
    }
}

/// The paths of one round that are still running, and those that went on
/// to the next round through `continue`.
#[derive(Clone)]
struct Paths {
    alive: String,
    continued: String,
}

struct Round<'a> {
    tr: Translator<'a>,
    /// The variables the loop assigns: their integer type, or `None` if
    /// they are not followed.
    tracked: HashMap<String, Option<BuiltinType>>,
    /// False once the round contains something that is not modelled.
    ok: bool,
}

fn and(a: &str, b: &str) -> String {
    match (a, b) {
        ("true", x) | (x, "true") => x.to_string(),
        ("false", _) | (_, "false") => "false".to_string(),
        _ => format!("(and {} {})", a, b),
    }
}

fn or(a: &str, b: &str) -> String {
    match (a, b) {
        ("false", x) | (x, "false") => x.to_string(),
        ("true", _) | (_, "true") => "true".to_string(),
        _ => format!("(or {} {})", a, b),
    }
}

fn ite(c: &str, a: &str, b: &str) -> String {
    if a == b {
        a.to_string()
    } else {
        match c {
            "true" => a.to_string(),
            "false" => b.to_string(),
            _ => format!("(ite {} {} {})", c, a, b),
        }
    }
}

/// `break`, `continue` or `return` that would leave this statement list
/// (a `break` inside a nested loop only leaves that loop).
fn escapes(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Return { .. } => true,
        Stmt::If { then, otherwise, .. } => escapes(then) || escapes(otherwise),
        Stmt::Match { cases, .. } => cases.iter().any(|c| escapes(&c.body)),
        Stmt::TryCatch { body, handler, .. } => escapes(body) || escapes(handler),
        Stmt::While { body, .. } | Stmt::For { body, .. } => returns(body),
        _ => false,
    })
}

fn returns(stmts: &[Stmt]) -> bool {
    let mut found = false;
    for_each_stmt(stmts, &mut |s| found |= matches!(s, Stmt::Return { .. }));
    found
}

/// The variables a statement list assigns or declares.
fn written(stmts: &[Stmt]) -> Vec<String> {
    let mut out = Vec::new();
    for_each_stmt(stmts, &mut |s| {
        let name = match s {
            Stmt::Var(d) => &d.name,
            Stmt::Array(d) => &d.name,
            Stmt::Pointer(d) => &d.name,
            Stmt::Assign { target: LValue::Ident(n), .. } => n,
            _ => return,
        };
        if !out.contains(name) {
            out.push(name.clone());
        }
    });
    out
}

impl Round<'_> {
    /// Stores `value` in `name` on the paths that are still running.
    fn set(&mut self, name: &str, value: String, paths: &Paths) {
        let old = self.tr.vars.get(name).cloned().unwrap_or_else(|| self.tr.q.fresh());
        self.tr.vars.insert(name.to_string(), ite(&paths.alive, &value, &old));
    }

    fn forget(&mut self, names: &[String], paths: &Paths) {
        for n in names {
            let unknown = self.tr.q.fresh();
            self.set(n, unknown, paths);
        }
    }

    fn assign(&mut self, name: &str, value: &Expr, declared: Option<&TypeRef>, paths: &Paths) {
        // A declaration inside the loop gives the variable its type.
        if let Some(ty) = declared {
            let b = match &ty.base {
                TypeBase::Builtin(b) if b.is_unsigned() || b.is_signed() => Some(*b),
                _ => None,
            };
            self.tracked.insert(name.to_string(), b);
        }
        let v = self.tr.int(value);
        let stored = match self.tracked.get(name).copied().flatten() {
            Some(b) => stored(b, &v),
            None => None,
        };
        let value = stored.unwrap_or_else(|| self.tr.q.fresh());
        self.set(name, value, paths);
    }

    fn run(&mut self, stmts: &[Stmt], paths: &mut Paths) {
        for s in stmts {
            match s {
                Stmt::Var(d) => match &d.value {
                    Some(v) => self.assign(&d.name, v, Some(&d.ty), paths),
                    None => self.forget(std::slice::from_ref(&d.name), paths),
                },
                Stmt::Array(d) => self.forget(std::slice::from_ref(&d.name), paths),
                Stmt::Pointer(d) => self.forget(std::slice::from_ref(&d.name), paths),
                Stmt::Assign { target: LValue::Ident(n), value, .. } => self.assign(n, value, None, paths),
                Stmt::If { cond, then, otherwise, .. } => {
                    let c = self.tr.boolean(cond);
                    let before = self.tr.vars.clone();
                    let mut a = Paths { alive: and(&paths.alive, &c), continued: paths.continued.clone() };
                    self.run(then, &mut a);
                    let after_then = std::mem::replace(&mut self.tr.vars, before);
                    let mut b = Paths { alive: and(&paths.alive, &format!("(not {})", c)), continued: paths.continued.clone() };
                    self.run(otherwise, &mut b);
                    let names: Vec<String> = after_then.keys().chain(self.tr.vars.keys()).cloned().collect();
                    for n in names {
                        let x = after_then.get(&n).cloned();
                        let y = self.tr.vars.get(&n).cloned();
                        let merged = match (x, y) {
                            (Some(x), Some(y)) => ite(&c, &x, &y),
                            // Declared in one branch only: not known after it.
                            _ => self.tr.q.fresh(),
                        };
                        self.tr.vars.insert(n, merged);
                    }
                    paths.alive = or(&a.alive, &b.alive);
                    paths.continued = or(&a.continued, &b.continued);
                }
                Stmt::Match { cases, .. } => {
                    let bodies: Vec<Stmt> = cases.iter().flat_map(|c| c.body.iter().cloned()).collect();
                    self.ok &= !escapes(&bodies);
                    self.forget(&written(&bodies), paths);
                }
                Stmt::TryCatch { body, handler, .. } => {
                    let both: Vec<Stmt> = body.iter().chain(handler).cloned().collect();
                    self.ok &= !escapes(&both);
                    self.forget(&written(&both), paths);
                }
                Stmt::While { body, .. } => {
                    self.forget(&written(body), paths);
                    self.may_leave(body, paths);
                }
                Stmt::For { init, update, body, .. } => {
                    let mut all: Vec<Stmt> = vec![(**init).clone(), (**update).clone()];
                    all.extend(body.iter().cloned());
                    self.forget(&written(&all), paths);
                    self.may_leave(body, paths);
                }
                Stmt::Continue { .. } => {
                    paths.continued = or(&paths.continued, &paths.alive);
                    paths.alive = "false".to_string();
                }
                Stmt::Break { .. } | Stmt::Return { .. } => paths.alive = "false".to_string(),
                _ => {}
            }
        }
    }

    /// A nested loop with a `return` may end the round.
    fn may_leave(&mut self, body: &[Stmt], paths: &mut Paths) {
        if returns(body) {
            let stays = self.tr.q.fresh();
            paths.alive = and(&paths.alive, &format!("(= {} 0)", stays));
        }
    }
}

/// Values that might go down: `b - a` for a comparison `a < b`, and so on.
fn candidates(cond: &Expr, body: &[Stmt], tracked: &[String]) -> Vec<Expr> {
    let mut tests: Vec<Expr> = Vec::new();
    let mut add_tests = |e: &Expr| {
        let mut parts = Vec::new();
        split_and(e, &mut parts);
        for p in parts {
            for_each_expr(p, &mut |x| {
                if matches!(x, Expr::Binary { op: BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::Ne | BinaryOp::Eq, .. }) {
                    tests.push(x.clone());
                }
            });
        }
    };
    add_tests(cond);
    // A test that guards a `break` bounds the loop as well.
    for_each_stmt(body, &mut |s| {
        if let Stmt::If { cond, .. } = s {
            add_tests(cond);
        }
    });
    let sub = |a: &Expr, b: &Expr| Expr::Binary { op: BinaryOp::Sub, left: Box::new(a.clone()), right: Box::new(b.clone()) };
    let mut out: Vec<Expr> = Vec::new();
    let mut push = |e: Expr| {
        if !out.contains(&e) && out.len() < 12 {
            out.push(e);
        }
    };
    for t in &tests {
        let Expr::Binary { op, left, right } = t else { continue };
        let zero = |e: &Expr| matches!(e, Expr::Literal(Literal::Unsigned(0)) | Expr::Literal(Literal::Signed(0)));
        // Either side may be the one that moves, and a test that guards
        // a `break` holds the other way round in the rounds that go on.
        if zero(right) {
            push((**left).clone());
        } else if zero(left) {
            push((**right).clone());
        } else {
            match op {
                BinaryOp::Lt | BinaryOp::Le => {
                    push(sub(right, left));
                    push(sub(left, right));
                }
                _ => {
                    push(sub(left, right));
                    push(sub(right, left));
                }
            }
        }
    }
    for n in tracked {
        push(Expr::Ident(n.clone()));
    }
    out
}

impl An {
    /// Asks Z3 for a value that goes down in every round. `None` if there
    /// is no Z3, the loop is not modelled, or no candidate works.
    pub(crate) fn ranking_argument(&mut self, cx: &Ctx, init: Option<&Stmt>, cond: &Expr, update: Option<&Stmt>, body: &[Stmt], fx: &LoopEffects) -> Option<String> {
        self.solver()?;
        // Nothing the loop runs may change a variable of the loop or of
        // the condition behind its back.
        let mut mentioned: Vec<String> = fx.assigned.iter().cloned().collect();
        for_each_expr(cond, &mut |x| {
            if let Expr::Ident(n) = x {
                mentioned.push(n.clone());
            }
        });
        if mentioned.iter().any(|n| fx.hidden_write(n)) {
            return None;
        }
        let mut types = self.var_types(cx);
        if let Some(Stmt::Var(d)) = init {
            types.insert(d.name.clone(), d.ty.clone());
        }
        let reads = cx.reads();
        let mut program = Program { an: self, ns: cx.ns.clone(), types };
        let int_types: HashMap<String, Option<BuiltinType>> = fx.assigned.iter().map(|n| (n.clone(), program.int_type(n))).collect();
        let mut round = Round { tr: Translator::new(&mut program), tracked: int_types, ok: true };
        round.tr.members_change = fx.member_write(None) || !fx.callee_names.is_empty();
        // In a type body every member read moves the cursor.
        round.tr.cursor_changes = fx.dollar_assigned || fx.callee_cursor || reads;

        // The start of a round: each followed variable is some value of its type.
        let names: Vec<String> = round.tracked.keys().cloned().collect();
        for n in &names {
            let start = match round.tracked[n] {
                Some(b) => {
                    let c = round.tr.q.constant(&format!("var:{}", n));
                    if let Some(range) = in_range(b, &c) {
                        round.tr.q.asserts.push(range);
                    }
                    c
                }
                None => round.tr.q.fresh(),
            };
            round.tr.vars.insert(n.clone(), start);
        }
        let followed: Vec<String> = {
            let mut v: Vec<String> = names.iter().filter(|n| round.tracked[*n].is_some()).cloned().collect();
            v.sort();
            v
        };
        let goes_on = round.tr.boolean(cond);
        let ranks = candidates(cond, body, &followed);
        let before: Vec<String> = ranks.iter().map(|r| round.tr.int(r)).collect();

        let mut paths = Paths { alive: "true".to_string(), continued: "false".to_string() };
        round.run(body, &mut paths);
        if let Some(u) = update {
            // `continue` goes on to the update.
            paths = Paths { alive: or(&paths.alive, &paths.continued), continued: "false".to_string() };
            round.run(std::slice::from_ref(u), &mut paths);
        }
        if !round.ok {
            return None;
        }
        let completes = or(&paths.alive, &paths.continued);
        let after: Vec<String> = ranks.iter().map(|r| round.tr.int(r)).collect();
        let query = round.tr.q.clone();
        drop(round);
        // A body that always breaks or returns runs once.
        if self.solver()?.unsat(&query, &[goes_on.clone(), completes.clone()]) == Some(true) {
            return Some("no round goes on to another: the body always leaves the loop (checked with Z3)".to_string());
        }
        for ((rank, r0), r1) in ranks.iter().zip(&before).zip(&after) {
            // No round goes on with the value below zero or not smaller.
            let refuted = vec![goes_on.clone(), completes.clone(), format!("(not (and (>= {} 0) (< {} {})))", r0, r1, r0)];
            if self.solver()?.unsat(&query, &refuted) == Some(true) {
                return Some(format!("`{}` goes down in every round and stays at or above zero (checked with Z3)", show(rank)));
            }
        }
        None
    }
}
