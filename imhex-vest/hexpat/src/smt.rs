//! A small bridge to the Z3 solver, used where a syntactic check is not
//! enough: "does some value decrease in every round of this loop?"
//! (`termination`) and "can these two branch conditions hold together?"
//! (`lint`).
//!
//! Z3 is optional. It is looked for in `$HEXPAT_Z3` (a path, or `off`), on
//! the `PATH`, and where `scripts/setup-verus.sh` puts it. Without it the
//! callers fall back to their syntactic checks and prove less.
//!
//! Expressions are translated to SMT integers. The interpreter computes in
//! 128 bits and only cuts a value down when it is stored in a typed
//! variable, so mathematical integers are the right model as long as no
//! intermediate value leaves 128 bits; the translation assumes that.
//! Everything the translation does not model (floats, strings other than
//! for equality, bit operations without a constant mask, calls with
//! effects) becomes a fresh unknown, which can make a proof fail but not
//! succeed wrongly.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::ast::*;

/// Where the Z3 binary is, if there is one to use.
pub fn find_z3() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("HEXPAT_Z3") {
        if v == "off" || v.is_empty() {
            return None;
        }
        let p = PathBuf::from(v);
        return p.is_file().then_some(p);
    }
    let mut candidates: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join("z3")).collect()).unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join("verus/verus-x86-linux/z3"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// True if a Z3 binary was found.
pub fn available() -> bool {
    find_z3().is_some()
}

/// A running Z3 process that answers one query after another.
pub(crate) struct Z3 {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Z3 {
    pub(crate) fn start() -> Option<Z3> {
        let path = find_z3()?;
        let mut child = Command::new(path).args(["-in", "-smt2"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);
        let mut z3 = Z3 { child, stdin, stdout };
        // A query that takes longer than this counts as "not proven".
        z3.stdin.write_all(b"(set-option :timeout 2000)\n").ok()?;
        Some(z3)
    }

    /// Is the conjunction of the query's assertions unsatisfiable?
    /// `None` if Z3 does not know or failed.
    pub(crate) fn unsat(&mut self, query: &Query, extra: &[String]) -> Option<bool> {
        let mut text = String::from("(push 1)\n");
        text.push_str(&query.declarations());
        for a in query.asserts.iter().chain(extra) {
            text.push_str(&format!("(assert {})\n", a));
        }
        text.push_str("(check-sat)\n(pop 1)\n");
        self.stdin.write_all(text.as_bytes()).ok()?;
        self.stdin.flush().ok()?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.stdout.read_line(&mut line).ok()? == 0 {
                return None;
            }
            match line.trim() {
                "unsat" => return Some(true),
                "sat" => return Some(false),
                "unknown" => return None,
                // An error names the problem and is followed by the answer
                // to `(check-sat)`; whatever that is, do not trust it.
                l if l.starts_with("(error") => {
                    let mut rest = String::new();
                    let _ = self.stdout.read_line(&mut rest);
                    return None;
                }
                _ => {}
            }
        }
    }
}

impl Drop for Z3 {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"(exit)\n");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The symbols and facts of one query.
#[derive(Default, Clone)]
pub(crate) struct Query {
    consts: BTreeMap<String, &'static str>,
    funs: BTreeMap<String, usize>,
    pub(crate) asserts: Vec<String>,
    fresh: usize,
    strings: HashMap<String, usize>,
}

impl Query {
    fn declarations(&self) -> String {
        let mut out = String::from(
            "(define-fun tdiv ((a Int) (b Int)) Int (ite (>= a 0) (ite (> b 0) (div a b) (- (div a (- b)))) (ite (> b 0) (- (div (- a) b)) (div (- a) (- b)))))\n",
        );
        for (name, sort) in &self.consts {
            out.push_str(&format!("(declare-const {} {})\n", name, sort));
        }
        for (name, arity) in &self.funs {
            out.push_str(&format!("(declare-fun {} ({}) Int)\n", name, vec!["Int"; *arity].join(" ")));
        }
        out
    }

    /// A named integer constant; the same name is the same value.
    pub(crate) fn constant(&mut self, name: &str) -> String {
        let s = symbol(name);
        self.consts.entry(s.clone()).or_insert("Int");
        s
    }

    /// An integer nothing is known about.
    pub(crate) fn fresh(&mut self) -> String {
        self.fresh += 1;
        let s = symbol(&format!("?{}", self.fresh));
        self.consts.insert(s.clone(), "Int");
        s
    }

    fn fresh_bool(&mut self) -> String {
        self.fresh += 1;
        let s = symbol(&format!("?b{}", self.fresh));
        self.consts.insert(s.clone(), "Bool");
        s
    }

    /// An unknown function of its arguments: equal arguments, equal value.
    fn apply(&mut self, name: &str, args: &[String]) -> String {
        if args.is_empty() {
            return self.constant(name);
        }
        let s = symbol(&format!("{}/{}", name, args.len()));
        self.funs.insert(s.clone(), args.len());
        format!("({} {})", s, args.join(" "))
    }
}

fn symbol(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c == '|' || c == '\\' { '_' } else { c }).collect();
    format!("|{}|", clean)
}

fn number(n: i128) -> String {
    if n < 0 {
        format!("(- {})", n.unsigned_abs())
    } else {
        n.to_string()
    }
}

fn pow2(bits: u64) -> String {
    // 2^128 does not fit in i128; write it out.
    let mut digits = vec![1u8];
    for _ in 0..bits {
        let mut carry = 0;
        for d in digits.iter_mut() {
            let v = *d * 2 + carry;
            *d = v % 10;
            carry = v / 10;
        }
        if carry > 0 {
            digits.push(carry);
        }
    }
    digits.iter().rev().map(|d| (b'0' + d) as char).collect()
}

/// The value `x` has after being stored in a variable of type `b`.
pub(crate) fn stored(b: BuiltinType, x: &str) -> Option<String> {
    let bits = b.size()? * 8;
    if b.is_unsigned() || matches!(b, BuiltinType::Char | BuiltinType::Char16) {
        Some(format!("(mod {} {})", x, pow2(bits)))
    } else if b.is_signed() {
        Some(format!("(- (mod (+ {} {}) {}) {})", x, pow2(bits - 1), pow2(bits), pow2(bits - 1)))
    } else if b == BuiltinType::Bool {
        Some(format!("(ite (= {} 0) 0 1)", x))
    } else {
        None
    }
}

/// The range of a variable of type `b`, as a fact about `x`.
pub(crate) fn in_range(b: BuiltinType, x: &str) -> Option<String> {
    let bits = b.size()? * 8;
    if b.is_unsigned() || matches!(b, BuiltinType::Char | BuiltinType::Char16) {
        Some(format!("(and (>= {} 0) (< {} {}))", x, x, pow2(bits)))
    } else if b.is_signed() {
        Some(format!("(and (>= {} (- {})) (< {} {}))", x, pow2(bits - 1), x, pow2(bits - 1)))
    } else if b == BuiltinType::Bool {
        Some(format!("(and (>= {} 0) (<= {} 1))", x, x))
    } else {
        None
    }
}

/// How a call is modelled.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallKind {
    /// The result depends only on the arguments.
    Pure,
    /// It also depends on the cursor and on what can be read through
    /// patterns (a native function that looks at the data).
    Reads,
    /// Nothing is known about the result.
    Unknown,
}

/// What the translation needs to know about the program around an
/// expression.
pub(crate) trait Context {
    fn call(&mut self, name: &[String]) -> CallKind;
    /// The value of `E::A`, if it is a constant with a known value.
    fn constant(&mut self, path: &[String]) -> Option<i128>;
    /// The type of a variable that is not tracked, for its range.
    fn type_of(&mut self, name: &str) -> Option<BuiltinType>;
}

/// Translates expressions in a given state of the variables.
pub(crate) struct Translator<'a> {
    pub(crate) q: Query,
    /// The current value of each variable the loop assigns.
    pub(crate) vars: HashMap<String, String>,
    /// What can be read through patterns (`a.b`, `a[i]`) may have changed
    /// since the last read: every read is a new unknown.
    pub(crate) members_change: bool,
    /// The cursor may have moved since the last read.
    pub(crate) cursor_changes: bool,
    pub(crate) cx: &'a mut dyn Context,
}

/// A term and whether it is a Bool (otherwise an Int).
type Term = (String, bool);

impl<'a> Translator<'a> {
    pub(crate) fn new(cx: &'a mut dyn Context) -> Self {
        Translator { q: Query::default(), vars: HashMap::new(), members_change: false, cursor_changes: false, cx }
    }

    pub(crate) fn int(&mut self, e: &Expr) -> String {
        let (t, is_bool) = self.term(e);
        if is_bool {
            format!("(ite {} 1 0)", t)
        } else {
            t
        }
    }

    pub(crate) fn boolean(&mut self, e: &Expr) -> String {
        let (t, is_bool) = self.term(e);
        if is_bool {
            t
        } else {
            format!("(not (= {} 0))", t)
        }
    }

    /// The cursor: some offset, never negative.
    fn cursor(&mut self) -> String {
        let c = if self.cursor_changes { self.q.fresh() } else { self.q.constant("$") };
        let fact = format!("(>= {} 0)", c);
        if !self.q.asserts.contains(&fact) {
            self.q.asserts.push(fact);
        }
        c
    }

    /// An expression that is not modelled: an unknown function of the
    /// tracked variables it mentions (and of the cursor, if it uses it).
    fn opaque(&mut self, e: &Expr) -> String {
        let mut reads_members = false;
        let mut uses_cursor = false;
        let mut names: Vec<String> = Vec::new();
        for_each(e, &mut |x| match x {
            Expr::Member { .. } | Expr::Index { .. } | Expr::Parent | Expr::This => reads_members = true,
            Expr::Dollar => uses_cursor = true,
            Expr::Ident(n) if !names.contains(n) => names.push(n.clone()),
            _ => {}
        });
        if (reads_members && self.members_change) || (uses_cursor && self.cursor_changes) {
            return self.q.fresh();
        }
        let mut args: Vec<String> = names.iter().filter_map(|n| self.vars.get(n).cloned()).collect();
        if uses_cursor {
            args.push(self.cursor());
        }
        let key = format!("expr:{:x}", hash(&format!("{:?}", e)));
        self.q.apply(&key, &args)
    }

    fn term(&mut self, e: &Expr) -> Term {
        match e {
            Expr::Literal(Literal::Unsigned(n)) => (n.to_string(), false),
            Expr::Literal(Literal::Signed(n)) => (number(*n), false),
            Expr::Literal(Literal::Char(c)) => (c.to_string(), false),
            Expr::Literal(Literal::Bool(b)) => (b.to_string(), true),
            // Strings are only compared for equality: one number per string.
            Expr::Literal(Literal::String(s)) => {
                let next = self.q.strings.len();
                let id = *self.q.strings.entry(s.clone()).or_insert(next);
                (format!("(- {})", id + 1_000_000_007), false)
            }
            Expr::Literal(Literal::Float(_)) => (self.q.fresh(), false),
            Expr::Ident(n) => match self.vars.get(n) {
                Some(v) => (v.clone(), false),
                None => {
                    let c = self.q.constant(&format!("var:{}", n));
                    if let Some(range) = self.cx.type_of(n).and_then(|b| in_range(b, &c)) {
                        if !self.q.asserts.contains(&range) {
                            self.q.asserts.push(range);
                        }
                    }
                    (c, false)
                }
            },
            Expr::Scoped(path) => match self.cx.constant(path) {
                Some(v) => (number(v), false),
                None => (self.q.constant(&format!("const:{}", path.join("::"))), false),
            },
            Expr::Dollar => (self.cursor(), false),
            Expr::Unary { op, operand } => match op {
                UnaryOp::Plus => (self.int(operand), false),
                UnaryOp::Neg => (format!("(- {})", self.int(operand)), false),
                UnaryOp::Not => (format!("(not {})", self.boolean(operand)), true),
                // `~` of an unsigned value is taken in 128 bits.
                UnaryOp::BitNot => (self.q.fresh(), false),
            },
            Expr::Binary { op, left, right } => self.binary(*op, left, right),
            Expr::Ternary { cond, then, otherwise } => {
                let c = self.boolean(cond);
                let (a, a_bool) = self.term(then);
                let (b, b_bool) = self.term(otherwise);
                if a_bool && b_bool {
                    (format!("(ite {} {} {})", c, a, b), true)
                } else {
                    let a = if a_bool { format!("(ite {} 1 0)", a) } else { a };
                    let b = if b_bool { format!("(ite {} 1 0)", b) } else { b };
                    (format!("(ite {} {} {})", c, a, b), false)
                }
            }
            Expr::Cast { ty: TypeRef { base: TypeBase::Builtin(b), .. }, value } => {
                let v = self.int(value);
                match stored(*b, &v) {
                    Some(t) => (t, false),
                    None => (self.opaque(e), false),
                }
            }
            // `$[i]` is the byte at i: the data does not change.
            Expr::Index { object, index } if **object == Expr::Dollar => {
                let i = self.int(index);
                let byte = self.q.apply("data", &[i]);
                let range = format!("(and (>= {} 0) (<= {} 255))", byte, byte);
                self.q.asserts.push(range);
                (byte, false)
            }
            Expr::Call { name, args, .. } => {
                let kind = self.cx.call(name);
                let mut terms: Vec<String> = args.iter().map(|a| self.int(a)).collect();
                let result = match kind {
                    CallKind::Unknown => self.q.fresh(),
                    CallKind::Reads if self.members_change => self.q.fresh(),
                    CallKind::Reads => {
                        terms.push(self.cursor());
                        self.q.apply(&format!("call:{}", name.join("::")), &terms)
                    }
                    CallKind::Pure => self.q.apply(&format!("call:{}", name.join("::")), &terms),
                };
                // What is known about a result from the name alone.
                let last = name.last().map(|s| s.as_str()).unwrap_or("");
                let bytes = args.get(1).and_then(literal).filter(|n| *n >= 1 && *n <= 16);
                let fact = match (last, bytes) {
                    ("read_unsigned", Some(n)) => Some(format!("(and (>= {} 0) (< {} {}))", result, result, pow2(n as u64 * 8))),
                    ("size" | "length" | "member_count" | "base_address", _) => Some(format!("(>= {} 0)", result)),
                    _ => None,
                };
                if let Some(f) = fact {
                    if !self.q.asserts.contains(&f) {
                        self.q.asserts.push(f);
                    }
                }
                (result, false)
            }
            _ => (self.opaque(e), false),
        }
    }

    fn binary(&mut self, op: BinaryOp, left: &Expr, right: &Expr) -> Term {
        use BinaryOp::*;
        let string = |e: &Expr| matches!(e, Expr::Literal(Literal::String(_)));
        let float = |e: &Expr| matches!(e, Expr::Literal(Literal::Float(_)));
        match op {
            And | Or | Xor => {
                let (a, b) = (self.boolean(left), self.boolean(right));
                let name = match op {
                    And => "and",
                    Or => "or",
                    _ => "xor",
                };
                (format!("({} {} {})", name, a, b), true)
            }
            Eq | Ne if !float(left) && !float(right) => {
                let (a, b) = (self.int(left), self.int(right));
                (if op == Eq { format!("(= {} {})", a, b) } else { format!("(not (= {} {}))", a, b) }, true)
            }
            Lt | Gt | Le | Ge if !string(left) && !string(right) && !float(left) && !float(right) => {
                let (a, b) = (self.int(left), self.int(right));
                (format!("({} {} {})", op.symbol(), a, b), true)
            }
            Eq | Ne | Lt | Gt | Le | Ge => (self.q.fresh_bool(), true),
            _ if string(left) || string(right) || float(left) || float(right) => (self.q.fresh(), false),
            Add | Sub | Mul => {
                let (a, b) = (self.int(left), self.int(right));
                (format!("({} {} {})", op.symbol(), a, b), false)
            }
            Div => {
                let (a, b) = (self.int(left), self.int(right));
                (format!("(tdiv {} {})", a, b), false)
            }
            Rem => {
                let (a, b) = (self.int(left), self.int(right));
                (format!("(- {} (* {} (tdiv {} {})))", a, b, a, b), false)
            }
            Shr | Shl => match literal(right) {
                Some(k) if k < 120 => {
                    let a = self.int(left);
                    // An arithmetic shift right is a floor division.
                    (format!("({} {} {})", if op == Shr { "div" } else { "*" }, a, pow2(k as u64)), false)
                }
                _ => (self.q.fresh(), false),
            },
            BitAnd => {
                let (value, mask) = match (literal(left), literal(right)) {
                    (_, Some(m)) => (left, Some(m)),
                    (Some(m), _) => (right, Some(m)),
                    _ => (left, None),
                };
                match mask {
                    // A mask of low bits is a remainder.
                    Some(m) if m < u128::MAX && (m + 1).is_power_of_two() => {
                        let a = self.int(value);
                        (format!("(mod {} {})", a, m + 1), false)
                    }
                    Some(m) => {
                        let r = self.q.fresh();
                        self.q.asserts.push(format!("(and (>= {} 0) (<= {} {}))", r, r, m));
                        (r, false)
                    }
                    None => (self.q.fresh(), false),
                }
            }
            BitOr | BitXor => (self.q.fresh(), false),
        }
    }
}

fn literal(e: &Expr) -> Option<u128> {
    match e {
        Expr::Literal(Literal::Unsigned(n)) => Some(*n),
        Expr::Literal(Literal::Signed(n)) => u128::try_from(*n).ok(),
        _ => None,
    }
}

fn hash(s: &str) -> u64 {
    // FNV-1a: stable across runs, which keeps queries reproducible.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn for_each(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    crate::termination::for_each_expr(e, f)
}
