use std::fmt;

use anyhow::{Context, Result, bail};

use super::{Expr, Op, Value};
use crate::detector::syntax;
use crate::text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Any,
    Bool,
    Number,
    Text,
    List,
    Map,
}

impl Kind {
    pub const fn of(value: &Value) -> Self {
        match value {
            Value::Nil => Self::Any,
            Value::Bool(_) => Self::Bool,
            Value::Int(_) | Value::Float(_) => Self::Number,
            Value::Str(_) => Self::Text,
            Value::List(_) => Self::List,
            Value::Map(_) | Value::Captures(_) => Self::Map,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Any => "anything",
            Self::Bool => "true or false",
            Self::Number => "a number",
            Self::Text => "a text",
            Self::List => "a list",
            Self::Map => "a map",
        })
    }
}

const TEXTS: &[Kind] = &[Kind::Text, Kind::List];
const TEXT: &[Kind] = &[Kind::Text];
const NUMBER: &[Kind] = &[Kind::Number];
const BOOL: &[Kind] = &[Kind::Bool];
const LIST: &[Kind] = &[Kind::List];
const SIZED: &[Kind] = &[Kind::Text, Kind::List, Kind::Map];
const ALL: &[Kind] = &[];

const FINDING: [(&str, Kind); 14] = [
    ("secret", Kind::Text),
    ("match", Kind::Text),
    ("line", Kind::Text),
    ("rule_id", Kind::Text),
    ("description", Kind::Text),
    ("confidence", Kind::Text),
    ("context", Kind::Text),
    ("fragment_raw", Kind::Text),
    ("entropy", Kind::Text),
    ("captures", Kind::Map),
    ("match_start_idx", Kind::Number),
    ("match_end_idx", Kind::Number),
    ("match_line_start_idx", Kind::Number),
    ("match_line_end_idx", Kind::Number),
];
const ATTRIBUTES: [(&str, Kind); 1] = [("path", Kind::Text)];
const INPUTS: [&str; 2] = ["finding", "attributes"];
const CLOSURES: [(&str, Kind); 4] = [
    ("map", Kind::List),
    ("filter", Kind::List),
    ("any", Kind::Bool),
    ("all", Kind::Bool),
];

struct Signature {
    given: &'static [&'static [Kind]],
    required: usize,
    gives: Kind,
}

const fn signature(given: &'static [&'static [Kind]], gives: Kind) -> Signature {
    Signature {
        given,
        required: given.len(),
        gives,
    }
}

const fn with_optional(given: &'static [&'static [Kind]], gives: Kind) -> Signature {
    Signature {
        given,
        required: given.len() - 1,
        gives,
    }
}

fn signature_of(name: &str) -> Result<Signature> {
    Ok(match name {
        "entropy" | "tokenRatio" => signature(&[TEXT], Kind::Number),
        "failsTokenEfficiency" => signature(&[TEXT], Kind::Bool),
        "matchesAny" | "containsAny" | "startsWithAny" | "intersects" => {
            signature(&[TEXTS, TEXTS], Kind::Bool)
        }
        "findMatch" => signature(&[TEXT, TEXT], Kind::Text),
        "setConfidence" | "lower" | "upper" | "trim" | "fromBase64" => {
            signature(&[TEXT], Kind::Text)
        }
        "len" => signature(&[SIZED], Kind::Number),
        "int" => signature(&[&[Kind::Number, Kind::Text]], Kind::Number),
        "max" | "min" => signature(&[NUMBER, NUMBER], Kind::Number),
        "string" => signature(&[&[Kind::Text, Kind::Number, Kind::Bool]], Kind::Text),
        "replace" => with_optional(&[TEXT, TEXT, TEXT, NUMBER], Kind::Text),
        "split" => signature(&[TEXT, TEXT], Kind::List),
        "join" => with_optional(&[TEXTS, TEXT], Kind::Text),
        "repeat" => signature(&[TEXT, NUMBER], Kind::Text),
        other => bail!("unknown function {other}"),
    })
}

fn literal(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Lit(Value::Str(text)) => Some(text),
        _ => None,
    }
}

fn is_captures(expr: &Expr) -> bool {
    let (Expr::Index(input, key) | Expr::Optional(input, key)) = expr else {
        return false;
    };
    matches!(&**input, Expr::Var(name) if name == "finding") && literal(key) == Some("captures")
}

fn check_patterns(expr: &Expr) -> Result<()> {
    let patterns = match expr {
        Expr::List(items) => items.iter().filter_map(literal).collect(),
        other => literal(other).into_iter().collect::<Vec<_>>(),
    };
    for pattern in patterns {
        syntax::check(&text::go_regex(pattern))
            .with_context(|| format!("invalid regex {pattern:?}"))?;
    }
    Ok(())
}

fn field(name: &str, key: &str) -> Result<Kind> {
    let fields: &[(&str, Kind)] = if name == "finding" {
        &FINDING
    } else {
        &ATTRIBUTES
    };
    fields.iter().find(|(known, _)| *known == key).map_or_else(
        || {
            let known: Vec<&str> = fields.iter().map(|(known, _)| *known).collect();
            bail!("{name} has no {key:?}, only {}", known.join(", "))
        },
        |(_, kind)| Ok(*kind),
    )
}

fn joined(left: Kind, right: Kind) -> Kind {
    if left == right { left } else { Kind::Any }
}

struct Names {
    known: Vec<(String, Kind)>,
    closures: usize,
}

impl Names {
    fn new(inputs: &[&str]) -> Self {
        Self {
            known: inputs
                .iter()
                .map(|name| ((*name).to_owned(), Kind::Map))
                .collect(),
            closures: 0,
        }
    }

    fn expect(&mut self, expr: &Expr, wanted: &[Kind], what: &str) -> Result<Kind> {
        match expr {
            Expr::Cond(test, then, other) => {
                self.expect(test, BOOL, "the condition of ?")?;
                let then = self.expect(then, wanted, what)?;
                return Ok(joined(then, self.expect(other, wanted, what)?));
            }
            Expr::Let(name, value, body) => {
                if INPUTS.contains(&name.as_str()) {
                    bail!("let cannot rename {name}");
                }
                let kind = self.kind(value)?;
                self.known.push((name.clone(), kind));
                let body = self.expect(body, wanted, what);
                self.known.pop();
                return body;
            }
            _ => {}
        }
        let kind = self.kind(expr)?;
        if kind != Kind::Any && !wanted.is_empty() && !wanted.contains(&kind) {
            let wanted: Vec<String> = wanted.iter().map(ToString::to_string).collect();
            bail!("{what} takes {}, not {kind}", wanted.join(" or "));
        }
        Ok(kind)
    }

    fn kind(&mut self, expr: &Expr) -> Result<Kind> {
        Ok(match expr {
            Expr::Lit(value) => Kind::of(value),
            Expr::Field(name) => field("finding", name)?,
            Expr::MatchesAny(target, _) | Expr::ContainsAny(target, _) => {
                self.expect(target, TEXTS, "a search")?;
                Kind::Bool
            }
            Expr::Hash if self.closures == 0 => bail!("# outside a closure"),
            Expr::Hash => Kind::Any,
            Expr::Var(name) => self
                .known
                .iter()
                .rev()
                .find(|(known, _)| known == name)
                .map(|(_, kind)| *kind)
                .with_context(|| format!("unknown name {name}"))?,
            Expr::List(items) => {
                for item in items {
                    self.kind(item)?;
                }
                Kind::List
            }
            Expr::Map(entries) => {
                for (_, value) in entries {
                    self.kind(value)?;
                }
                Kind::Map
            }
            Expr::Index(target, key) => self.index(target, key)?,
            Expr::Optional(target, key) => {
                let kind = self.index(target, key)?;
                if is_captures(target) { Kind::Any } else { kind }
            }
            Expr::Slice(target, start, end) => {
                for bound in [start, end].into_iter().flatten() {
                    self.expect(bound, NUMBER, "[:]")?;
                }
                self.expect(target, TEXTS, "[:]")?
            }
            Expr::Not(value) => self.expect(value, BOOL, "!")?,
            Expr::Neg(value) => self.expect(value, NUMBER, "-")?,
            Expr::Cond(..) | Expr::Let(..) => self.expect(expr, ALL, "")?,
            Expr::Lambda(_) => bail!("a closure is only allowed as a call argument"),
            Expr::Bin(op, left, right) => self.binary(*op, left, right)?,
            Expr::Call(name, args) => self.call(name, args)?,
        })
    }

    fn index(&mut self, target: &Expr, key: &Expr) -> Result<Kind> {
        if let (Expr::Var(name), Some(key)) = (target, literal(key))
            && INPUTS.contains(&name.as_str())
        {
            self.kind(target)?;
            return field(name, key);
        }
        let captures = is_captures(target);
        let target = self.expect(target, &[Kind::List, Kind::Map], "[]")?;
        let wanted = match target {
            Kind::Map => TEXT,
            Kind::List => NUMBER,
            _ => ALL,
        };
        self.expect(key, wanted, "[]")?;
        Ok(if captures { Kind::Text } else { Kind::Any })
    }

    fn both(&mut self, name: &str, left: &Expr, right: &Expr, wanted: &[Kind]) -> Result<Kind> {
        let left = self.expect(left, wanted, name)?;
        let right = self.expect(right, wanted, name)?;
        if left != right && left != Kind::Any && right != Kind::Any {
            bail!("{name} takes two values of one kind, not {left} and {right}");
        }
        Ok(joined(left, right))
    }

    fn binary(&mut self, op: Op, left: &Expr, right: &Expr) -> Result<Kind> {
        match op {
            Op::Or => self.both("||", left, right, BOOL)?,
            Op::And => self.both("&&", left, right, BOOL)?,
            Op::Eq => self.both("==", left, right, ALL)?,
            Op::Ne => self.both("!=", left, right, ALL)?,
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                self.both("a comparison", left, right, &[Kind::Number, Kind::Text])?
            }
            Op::Contains => self.both("contains", left, right, TEXT)?,
            Op::StartsWith => self.both("startsWith", left, right, TEXT)?,
            Op::EndsWith => self.both("endsWith", left, right, TEXT)?,
            Op::Matches => {
                check_patterns(right)?;
                self.both("matches", left, right, TEXT)?
            }
            Op::In => {
                self.kind(left)?;
                self.expect(right, &[Kind::List, Kind::Map], "in")?
            }
            Op::Add => return self.both("+", left, right, &[Kind::Number, Kind::Text]),
            Op::Sub | Op::Mul | Op::Div | Op::Rem => {
                self.both("arithmetic", left, right, NUMBER)?;
                return Ok(Kind::Number);
            }
            Op::Coalesce => return Ok(joined(self.kind(left)?, self.kind(right)?)),
        };
        Ok(Kind::Bool)
    }

    fn closure(&mut self, name: &str, args: &[Expr], gives: Kind) -> Result<Kind> {
        let [list, Expr::Lambda(body)] = args else {
            bail!("{name} takes a list and a closure");
        };
        self.expect(list, LIST, name)?;
        self.closures += 1;
        let wanted = if name == "map" { ALL } else { BOOL };
        let body = self.expect(body, wanted, &format!("the closure of {name}"));
        self.closures -= 1;
        body.map(|_| gives)
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Result<Kind> {
        if let Some((_, gives)) = CLOSURES.iter().find(|(known, _)| *known == name) {
            return self.closure(name, args, *gives);
        }
        let Signature {
            given,
            required,
            gives,
        } = signature_of(name)?;
        if args.len() < required || args.len() > given.len() {
            bail!("{name} takes {} values, not {}", given.len(), args.len());
        }
        for (arg, wanted) in args.iter().zip(given) {
            self.expect(arg, wanted, name)?;
        }
        if let ("matchesAny" | "findMatch", [_, patterns]) = (name, args) {
            check_patterns(patterns)?;
        }
        if let ("setConfidence", Some(level)) = (name, args.first().and_then(literal)) {
            super::confidence(level).with_context(|| format!("invalid confidence {level:?}"))?;
        }
        Ok(gives)
    }
}

pub fn check_filter(expr: &Expr) -> Result<()> {
    Names::new(&INPUTS)
        .expect(expr, BOOL, "a filter")
        .map(|_| ())
}

pub fn check_prefilter(expr: &Expr) -> Result<()> {
    Names::new(&INPUTS[1..])
        .expect(expr, BOOL, "a prefilter")
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::super::{Constants, Scope, Value, evaluate, parse};
    use super::{Kind, check_filter, check_prefilter};
    use crate::random::Pcg;

    fn mistake(source: &str) -> String {
        format!("{:#}", check_filter(&parse(source).unwrap()).unwrap_err())
    }

    #[test]
    fn names_the_mistake() {
        for (source, expected) in [
            (
                r#"entropi(finding["secret"]) < 3"#,
                "unknown function entropi",
            ),
            (
                r#"matchesAny(findings["secret"], ["a"])"#,
                "unknown name findings",
            ),
            (
                r#"matchesAny(finding.secrets, ["a"])"#,
                r#"finding has no "secrets", only secret, match, line"#,
            ),
            (
                r#"matchesAny(attributes["file"], ["a"])"#,
                r#"attributes has no "file", only path"#,
            ),
            (
                r#"matchesAny(finding["secret"])"#,
                "matchesAny takes 2 values, not 1",
            ),
            (
                r#"matchesAny(finding["secret"], ["ok", "("])"#,
                r#"invalid regex "(""#,
            ),
            (r#"finding["secret"] matches "[""#, r#"invalid regex "[""#),
            (
                r#"entropy(finding["secret"])"#,
                "a filter takes true or false, not a number",
            ),
            (
                r#"entropy(finding["match_start_idx"]) < 3"#,
                "entropy takes a text, not a number",
            ),
            (
                r#"finding["secret"] == 3"#,
                "== takes two values of one kind, not a text and a number",
            ),
            (
                r#"setConfidence("certain") == """#,
                r#"invalid confidence "certain": setConfidence takes low, medium or high"#,
            ),
            (
                r#"any(finding["secret"], {# == "a"})"#,
                "any takes a list, not a text",
            ),
            (r#"any(["a"], "a")"#, "any takes a list and a closure"),
            (
                r#"finding["secret"][0] == "a""#,
                "[] takes a list or a map, not a text",
            ),
            (
                "int(true) == 1",
                "int takes a number or a text, not true or false",
            ),
            (r#"# == "a""#, "# outside a closure"),
            ("let finding = 1; finding == 1", "let cannot rename finding"),
        ] {
            let refusal = mistake(source);
            assert!(refusal.contains(expected), "{source}: {refusal}");
        }
    }

    #[test]
    fn a_prefilter_knows_only_the_attributes() {
        let of = |source: &str| check_prefilter(&parse(source).unwrap());
        assert!(of(r#"matchesAny(attributes["path"], ["^a"])"#).is_ok());
        let refusal = of(r#"len(finding["secret"]) < 3"#).unwrap_err();
        assert_eq!(refusal.to_string(), "unknown name finding");
    }

    #[test]
    fn leaves_values_of_unknown_kind_to_the_evaluator() {
        for source in [
            r#"finding["captures"]["host"] == "a""#,
            r#"split(finding["secret"], ".")[0] == "a""#,
            r#"any(split(finding["line"], " "), {len(#) > 3 && # startsWith "a"})"#,
            r#"let name = "secret"; len(finding[name]) > 3"#,
        ] {
            check_filter(&parse(source).unwrap()).unwrap();
        }
    }

    struct Writer {
        rng: Pcg,
        slots: usize,
        broken: Option<usize>,
    }

    impl Writer {
        fn of(&mut self, wanted: &[Kind], depth: usize) -> String {
            let kinds = [Kind::Bool, Kind::Number, Kind::Text, Kind::List];
            let slot = self.slots;
            self.slots += 1;
            let kinds: Vec<Kind> = kinds
                .into_iter()
                .filter(|kind| wanted.contains(kind) != (self.broken == Some(slot)))
                .collect();
            let depth = depth.saturating_sub(1);
            match kinds[self.rng.below(kinds.len())] {
                Kind::Bool => self.bool(depth),
                Kind::Number => self.number(depth),
                Kind::Text => self.text(depth),
                _ => self.list(depth),
            }
        }

        fn bool(&mut self, depth: usize) -> String {
            const TEXTS: &[Kind] = &[Kind::Text, Kind::List];
            if depth == 0 {
                return self.rng.pick(&["true", "false"]).to_owned();
            }
            match self.rng.below(7) {
                0 => {
                    let (left, right) =
                        (self.of(&[Kind::Bool], depth), self.of(&[Kind::Bool], depth));
                    format!(
                        "({left} {} {right})",
                        self.rng.pick(&["&&", "||", "==", "!=", "and", "or"])
                    )
                }
                1 => format!("!{}", self.of(&[Kind::Bool], depth)),
                2 => {
                    let (left, right) = (
                        self.of(&[Kind::Number], depth),
                        self.of(&[Kind::Number], depth),
                    );
                    format!(
                        "({left} {} {right})",
                        self.rng.pick(&["<", "<=", ">", ">=", "=="])
                    )
                }
                3 => {
                    let (left, right) =
                        (self.of(&[Kind::Text], depth), self.of(&[Kind::Text], depth));
                    let operator = ["<", "==", "contains", "startsWith", "endsWith"];
                    format!("({left} {} {right})", self.rng.pick(&operator))
                }
                4 => {
                    let (left, right) = (self.of(TEXTS, depth), self.of(TEXTS, depth));
                    let function = ["matchesAny", "containsAny", "startsWithAny", "intersects"];
                    format!("{}({left}, {right})", self.rng.pick(&function))
                }
                5 => {
                    let test = self.of(&[Kind::Bool], depth);
                    let (then, other) =
                        (self.of(&[Kind::Bool], depth), self.of(&[Kind::Bool], depth));
                    format!("!({test} ? {then} : {other})")
                }
                _ => {
                    let list = self.of(&[Kind::List], depth);
                    let body = self.of(&[Kind::Bool], depth);
                    format!("{}({list}, {{{body}}})", self.rng.pick(&["any", "all"]))
                }
            }
        }

        fn number(&mut self, depth: usize) -> String {
            if depth == 0 {
                return self
                    .rng
                    .pick(&["0", "7", "2.5", r#"finding["match_end_idx"]"#])
                    .to_owned();
            }
            match self.rng.below(4) {
                0 => {
                    let (left, right) = (
                        self.of(&[Kind::Number], depth),
                        self.of(&[Kind::Number], depth),
                    );
                    format!("({left} {} {right})", self.rng.pick(&["+", "-", "*", "%"]))
                }
                1 => {
                    let (left, right) = (
                        self.of(&[Kind::Number], depth),
                        self.of(&[Kind::Number], depth),
                    );
                    format!("{}({left}, {right})", self.rng.pick(&["max", "min"]))
                }
                2 => format!("len({})", self.of(&[Kind::Text, Kind::List], depth)),
                _ => format!("entropy({})", self.of(&[Kind::Text], depth)),
            }
        }

        fn text(&mut self, depth: usize) -> String {
            if depth == 0 {
                return self
                    .rng
                    .pick(&[
                        r#""""#,
                        r#""a-b""#,
                        "finding.secret",
                        r#"attributes["path"]"#,
                    ])
                    .to_owned();
            }
            match self.rng.below(6) {
                0 => {
                    let (left, right) =
                        (self.of(&[Kind::Text], depth), self.of(&[Kind::Text], depth));
                    format!("({left} + {right})")
                }
                1 => {
                    let text = self.of(&[Kind::Text], depth);
                    format!("{}({text})", self.rng.pick(&["lower", "upper", "trim"]))
                }
                2 => format!("{}[{}:]", self.text(0), self.of(&[Kind::Number], depth)),
                3 => {
                    let (text, from) =
                        (self.of(&[Kind::Text], depth), self.of(&[Kind::Text], depth));
                    format!("replace({text}, {from}, {})", self.of(&[Kind::Text], depth))
                }
                4 => {
                    let value = self.of(&[Kind::Text], depth);
                    let body = self.of(&[Kind::Text], depth);
                    format!("(let name = {value}; name + {body})")
                }
                _ => format!("join({}, \"-\")", self.of(&[Kind::Text, Kind::List], depth)),
            }
        }

        fn list(&mut self, depth: usize) -> String {
            if depth == 0 {
                return self.rng.pick(&["[]", r#"["a", "b"]"#]).to_owned();
            }
            if self.rng.below(2) == 0 {
                let items: Vec<String> = (0..self.rng.below(3))
                    .map(|_| self.text(depth - 1))
                    .collect();
                return format!("[{}]", items.join(", "));
            }
            let (text, separator) = (self.of(&[Kind::Text], depth), self.of(&[Kind::Text], depth));
            format!("split({text}, {separator})")
        }
    }

    fn written(seed: u64, broken: Option<usize>) -> (String, usize) {
        let mut writer = Writer {
            rng: Pcg(seed),
            slots: 0,
            broken,
        };
        let source = writer.of(&[Kind::Bool], 4);
        (source, writer.slots)
    }

    #[test]
    fn accepts_what_the_evaluator_can_run_and_refuses_one_value_of_a_wrong_kind() {
        let finding = BTreeMap::from([
            ("secret", Value::string("aB3-x")),
            ("match_end_idx", Value::Int(5)),
        ]);
        let attributes = Value::Map(Arc::new(BTreeMap::from([(
            "path".to_owned(),
            Value::string("src/a.ts"),
        )])));
        for seed in 0..3_000 {
            let (source, slots) = written(seed, None);
            let filter = parse(&source).unwrap();
            check_filter(&filter).unwrap_or_else(|error| panic!("{source}: {error:#}"));
            let scope = Scope {
                finding: &finding,
                attributes: &attributes,
                confidence: RefCell::new(None),
            };
            let verdict = evaluate(&filter, &scope).map_err(|error| error.to_string());
            if let Err(error) = &verdict {
                assert_eq!(error, "the number is out of range", "{source}");
            }
            let folded = Constants::default().fold(filter);
            let again = evaluate(&folded, &scope).map_err(|error| error.to_string());
            assert_eq!(again, verdict, "{source}");
            let mut rng = Pcg(seed);
            let (source, _) = written(seed, Some(rng.below(slots)));
            assert!(check_filter(&parse(&source).unwrap()).is_err(), "{source}");
        }
    }
}
