//! Whether a value that is written out meets the conditions in its type.
//!
//! Only what `pkl:base` defines is evaluated, and only where it is certain:
//! `None` is for anything that running the program would be needed for.

use std::{cmp::Ordering, fmt, rc::Rc};

use regex_lite::Regex;

use super::{Analysis, Element, Type};
use crate::syntax::{Kind, Node};

/// A value known without running the program.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(Rc<str>),
    Regex(Rc<Regex>),
    Duration(Amount),
    DataSize(Amount),
    /// The elements may be uncertain while their number is not.
    List(Rc<[Option<Value>]>),
    Set(Rc<[Value]>),
    Map(Rc<[(Value, Value)]>),
}

/// A number of some unit.
#[derive(Clone, Copy, Debug)]
pub struct Amount {
    number: f64,
    unit: Unit,
}

#[derive(Clone, Copy, Debug)]
struct Unit {
    name: &'static str,
    /// How many of the smallest unit it is.
    size: f64,
}

const DURATION_UNITS: [Unit; 7] = [
    Unit {
        name: "ns",
        size: 1.0,
    },
    Unit {
        name: "us",
        size: 1e3,
    },
    Unit {
        name: "ms",
        size: 1e6,
    },
    Unit {
        name: "s",
        size: 1e9,
    },
    Unit {
        name: "min",
        size: 60e9,
    },
    Unit {
        name: "h",
        size: 3600e9,
    },
    Unit {
        name: "d",
        size: 86400e9,
    },
];

const DATA_SIZE_UNITS: [Unit; 11] = [
    Unit {
        name: "b",
        size: 1.0,
    },
    Unit {
        name: "kb",
        size: 1e3,
    },
    Unit {
        name: "mb",
        size: 1e6,
    },
    Unit {
        name: "gb",
        size: 1e9,
    },
    Unit {
        name: "tb",
        size: 1e12,
    },
    Unit {
        name: "pb",
        size: 1e15,
    },
    Unit {
        name: "kib",
        size: 1024.0,
    },
    Unit {
        name: "mib",
        size: 1_048_576.0,
    },
    Unit {
        name: "gib",
        size: 1_073_741_824.0,
    },
    Unit {
        name: "tib",
        size: 1_099_511_627_776.0,
    },
    Unit {
        name: "pib",
        size: 1_125_899_906_842_624.0,
    },
];

impl Amount {
    fn total(self) -> f64 {
        self.number * self.unit.size
    }
}

impl<'a> Analysis<'a> {
    /// The first condition of a type that a value does not meet, going by
    /// `Foo(…)` alone and not by what `Foo` is.
    pub fn failed_condition(&self, ty: &Type<'a>, value: Option<&Value>) -> Option<Node<'a>> {
        ty.constraint?
            .exprs()
            .find(|condition| matches!(self.evaluate(*condition, value), Some(Value::Bool(false))))
    }

    /// The value of an expression, where `this` is some value.
    pub fn evaluate(&self, expr: Node<'a>, this: Option<&Value>) -> Option<Value> {
        let of = |expr| self.evaluate(expr, this);
        let sides = || {
            let (left, right) = expr.operands()?;
            Some((of(left)?, of(right)?))
        };
        Some(match expr.kind() {
            Kind::NullExpr => Value::Null,
            Kind::TrueExpr => Value::Bool(true),
            Kind::FalseExpr => Value::Bool(false),
            Kind::IntExpr => Value::Int(parse_int(expr.text())?),
            Kind::FloatExpr => Value::Float(expr.text().replace('_', "").parse().ok()?),
            Kind::StringExpr | Kind::MultilineStringExpr => {
                Value::String(expr.string_value()?.into())
            }
            Kind::ThisExpr => this?.clone(),
            Kind::ParenthesizedExpr => of(expr.expr()?)?,
            Kind::TypeTestExpr => {
                let ty = self.value_type(&of(expr.expr()?)?);
                let tested = self.written_type(expr.type_child());
                if self.is_always(&ty, &tested) {
                    Value::Bool(true)
                } else if self.is_subtype(&ty, &tested) {
                    return None;
                } else {
                    Value::Bool(false)
                }
            }
            Kind::IfExpr => {
                let mut parts = expr.exprs();
                let holds = of(parts.next()?)?.bool()?;
                of(parts.nth(usize::from(!holds))?)?
            }
            Kind::AndExpr | Kind::OrExpr => {
                let (left, right) = expr.operands()?;
                let left = of(left)?.bool()?;
                // The right side only counts if the left one does not decide.
                let is_decided = left == expr.is(Kind::OrExpr);
                Value::Bool(if is_decided { left } else { of(right)?.bool()? })
            }
            Kind::CoalesceExpr => {
                let (left, right) = expr.operands()?;
                match of(left)? {
                    Value::Null => of(right)?,
                    left => left,
                }
            }
            Kind::NotExpr => Value::Bool(!of(expr.expr()?)?.bool()?),
            Kind::NegateExpr => match of(expr.expr()?)? {
                Value::Int(value) => Value::Int(value.checked_neg()?),
                Value::Float(value) => Value::Float(-value),
                Value::Duration(it) => Value::Duration(Amount {
                    number: -it.number,
                    ..it
                }),
                Value::DataSize(it) => Value::DataSize(Amount {
                    number: -it.number,
                    ..it
                }),
                _ => return None,
            },
            Kind::EqualityExpr => {
                let (left, right) = sides()?;
                let is_equal = expr.operator()?.is(Kind::Equal);
                Value::Bool(left.equals(&right)? == is_equal)
            }
            Kind::CompareExpr => {
                let (left, right) = sides()?;
                let ordering = left.compare(&right)?;
                Value::Bool(match expr.operator()?.kind() {
                    Kind::Less => ordering.is_lt(),
                    Kind::LessEqual => ordering.is_le(),
                    Kind::Greater => ordering.is_gt(),
                    Kind::GreaterEqual => ordering.is_ge(),
                    _ => return None,
                })
            }
            Kind::UnqualifiedAccess | Kind::QualifiedAccess => self.evaluate_access(expr, this)?,
            _ => return None,
        })
    }

    fn evaluate_access(&self, access: Node<'a>, this: Option<&Value>) -> Option<Value> {
        let name = access.name()?;
        let receiver = if access.is(Kind::QualifiedAccess) {
            self.evaluate(access.expr()?, this)?
        } else {
            let Element::Node(target) = self.access_target(access)? else {
                return None;
            };
            if !self.is_in_base(target) {
                return None;
            }
            if target.owner() == Some(self.base.module) {
                return self.construct(name, access, this);
            }
            this?.clone()
        };
        if access.is_property_access() {
            return receiver.property(name);
        }
        let arguments: Option<Vec<_>> = access
            .arguments()
            .map(|argument| self.evaluate(argument, this))
            .collect();
        receiver.call(name, &arguments?)
    }

    /// Calls a method of `pkl:base` that makes a value.
    fn construct(&self, name: &str, access: Node<'a>, this: Option<&Value>) -> Option<Value> {
        let arguments: Vec<_> = access
            .argument_list()?
            .exprs()
            .map(|argument| self.evaluate(argument, this))
            .collect();
        if name == "List" {
            return Some(Value::List(arguments.into()));
        }
        let arguments = arguments.into_iter().collect::<Option<Vec<_>>>()?;
        match (name, &*arguments) {
            ("Regex", [Value::String(pattern)]) => Regex::new(pattern)
                .ok()
                .map(|regex| Value::Regex(regex.into())),
            ("Set", _) => {
                let mut elements: Vec<Value> = Vec::new();
                for argument in arguments {
                    if !argument.is_in(elements.iter())? {
                        elements.push(argument);
                    }
                }
                Some(Value::Set(elements.into()))
            }
            ("Map", _) => {
                let mut entries: Vec<(Value, Value)> = Vec::new();
                for [key, value] in arguments.as_chunks().0 {
                    // A key that comes again would have to replace its value.
                    if key.is_in(entries.iter().map(|(key, _)| key))? {
                        return None;
                    }
                    entries.push((key.clone(), value.clone()));
                }
                Some(Value::Map(entries.into()))
            }
            _ => None,
        }
    }

    fn value_type(&self, value: &Value) -> Type<'a> {
        let base = &self.base;
        Type::class(match value {
            Value::String(value) => return Type::literal(value.clone()),
            Value::Null => base.null,
            Value::Bool(_) => base.boolean,
            Value::Int(_) => base.int,
            Value::Float(_) => base.float,
            Value::Regex(_) => base.regex,
            Value::Duration(_) => base.duration,
            Value::DataSize(_) => base.data_size,
            Value::List(_) => base.list,
            Value::Set(_) => base.set,
            Value::Map(_) => base.map,
        })
    }
}

/// The value of an integer literal, unless it is too large.
pub fn parse_int(text: &str) -> Option<i64> {
    let digits = text.replace('_', "");
    match digits.get(..2) {
        Some("0x") => i64::from_str_radix(&digits[2..], 16).ok(),
        Some("0o") => i64::from_str_radix(&digits[2..], 8).ok(),
        Some("0b") => i64::from_str_radix(&digits[2..], 2).ok(),
        _ => digits.parse().ok(),
    }
}

impl Value {
    fn bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            #[expect(
                clippy::cast_precision_loss,
                reason = "Pkl compares an Int to a Float so"
            )]
            Self::Int(value) => Some(*value as f64),
            Self::Float(value) => Some(*value),
            _ => None,
        }
    }

    fn equals(&self, other: &Self) -> Option<bool> {
        Some(match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Regex(a), Self::Regex(b)) => a.as_str() == b.as_str(),
            (Self::Duration(a), Self::Duration(b)) | (Self::DataSize(a), Self::DataSize(b)) => {
                a.total() == b.total()
            }
            (Self::List(a), Self::List(b)) => {
                a.len() == b.len() && {
                    let mut pairs = a.iter().zip(&**b);
                    pairs.try_fold(true, |equal, (a, b)| {
                        Some(equal && a.as_ref()?.equals(b.as_ref()?)?)
                    })?
                }
            }
            (Self::Set(_), Self::Set(_)) | (Self::Map(_), Self::Map(_)) => return None,
            _ => match (self.number(), other.number()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        })
    }

    fn is_in<'v>(&self, mut others: impl Iterator<Item = &'v Self>) -> Option<bool> {
        others.try_fold(false, |found, other| Some(found || self.equals(other)?))
    }

    /// `None` as well for what has no order.
    fn compare(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => Some(a.cmp(b)),
            (Self::Duration(a), Self::Duration(b)) | (Self::DataSize(a), Self::DataSize(b)) => {
                a.total().partial_cmp(&b.total())
            }
            _ => self.number()?.partial_cmp(&other.number()?),
        }
    }

    fn property(&self, name: &str) -> Option<Self> {
        let count = |count: usize| match name {
            "length" => i64::try_from(count).ok().map(Self::Int),
            "isEmpty" => Some(Self::Bool(count == 0)),
            "isNotEmpty" => Some(Self::Bool(count > 0)),
            _ => None,
        };
        match self {
            Self::Int(value) => match name {
                "isPositive" => Some(Self::Bool(*value >= 0)),
                "isNonZero" => Some(Self::Bool(*value != 0)),
                "isEven" => Some(Self::Bool(value % 2 == 0)),
                "isOdd" => Some(Self::Bool(value % 2 != 0)),
                "isFinite" => Some(Self::Bool(true)),
                "isInfinite" | "isNaN" => Some(Self::Bool(false)),
                _ => self.amount(name),
            },
            Self::Float(value) => match name {
                "isPositive" => Some(Self::Bool(*value >= 0.0)),
                "isNonZero" => Some(Self::Bool(*value != 0.0)),
                "isFinite" => Some(Self::Bool(value.is_finite())),
                "isInfinite" => Some(Self::Bool(value.is_infinite())),
                "isNaN" => Some(Self::Bool(value.is_nan())),
                _ => self.amount(name),
            },
            Self::Duration(amount) if name == "isPositive" => {
                Some(Self::Bool(amount.number >= 0.0))
            }
            Self::DataSize(amount) => {
                let is_binary = amount.unit.name.ends_with("ib");
                let is_byte = amount.unit.name == "b";
                match name {
                    "isPositive" => Some(Self::Bool(amount.number >= 0.0)),
                    "isBinaryUnit" => Some(Self::Bool(is_binary || is_byte)),
                    "isDecimalUnit" => Some(Self::Bool(!is_binary)),
                    _ => None,
                }
            }
            Self::String(value) => match name {
                // Pkl counts UTF-16 code units, as Java does.
                "length" => i64::try_from(value.encode_utf16().count())
                    .ok()
                    .map(Self::Int),
                "isBlank" => Some(Self::Bool(value.trim().is_empty())),
                "isNotBlank" => Some(Self::Bool(!value.trim().is_empty())),
                "isRegex" => is_regex(value).map(Self::Bool),
                _ => count(value.len()),
            },
            Self::List(elements) => count(elements.len()),
            Self::Set(elements) => count(elements.len()),
            Self::Map(entries) => count(entries.len()),
            _ => None,
        }
    }

    /// `5.min` or `1.5.gb`
    fn amount(&self, unit: &str) -> Option<Self> {
        let number = self.number()?;
        let find = |units: &[Unit]| units.iter().find(|it| it.name == unit).copied();
        if let Some(unit) = find(&DURATION_UNITS) {
            return Some(Self::Duration(Amount { number, unit }));
        }
        find(&DATA_SIZE_UNITS).map(|unit| Self::DataSize(Amount { number, unit }))
    }

    fn call(&self, name: &str, arguments: &[Self]) -> Option<Self> {
        let result = match (self, name, arguments) {
            (Self::Bool(a), "xor", [Self::Bool(b)]) => a ^ b,
            (Self::Bool(a), "implies", [Self::Bool(b)]) => !a || *b,
            (
                Self::Int(_) | Self::Float(_) | Self::Duration(_) | Self::DataSize(_),
                "isBetween",
                [start, end],
            ) => self.compare(start)?.is_ge() && self.compare(end)?.is_le(),
            (Self::String(value), "matches", [Self::Regex(regex)]) => {
                let whole = Regex::new(&format!(r"\A(?:{regex})\z")).ok()?;
                whole.is_match(value)
            }
            (Self::String(value), "contains", [Self::String(part)]) => value.contains(&**part),
            (Self::String(value), "contains", [Self::Regex(regex)]) => regex.is_match(value),
            (Self::String(value), "startsWith", [Self::String(part)]) => value.starts_with(&**part),
            (Self::String(value), "startsWith", [Self::Regex(regex)]) => {
                regex.find(value).is_some_and(|found| found.start() == 0)
            }
            (Self::String(value), "endsWith", [Self::String(part)]) => value.ends_with(&**part),
            (Self::String(value), "endsWith", [Self::Regex(regex)]) => regex
                .find_iter(value)
                .last()
                .is_some_and(|found| found.end() == value.len()),
            _ => return None,
        };
        Some(Self::Bool(result))
    }
}

/// Java knows syntax that this crate's expressions do not have, but hardly the other way around,
/// so what is refused here is only certain to be wrong if it ends in the middle of an escape.
fn is_regex(pattern: &str) -> Option<bool> {
    let backslashes = pattern.len() - pattern.trim_end_matches('\\').len();
    if Regex::new(pattern).is_ok() {
        Some(true)
    } else if backslashes % 2 == 1 {
        Some(false)
    } else {
        None
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn list(
            f: &mut fmt::Formatter<'_>,
            name: &str,
            values: impl Iterator<Item = String>,
        ) -> fmt::Result {
            write!(f, "{name}({})", values.collect::<Vec<_>>().join(", "))
        }
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::Float(value) => write!(f, "{value:?}"),
            Self::String(value) => write!(f, "\"{value}\""),
            Self::Regex(regex) => write!(f, "Regex(#\"{regex}\"#)"),
            Self::Duration(Amount { number, unit }) | Self::DataSize(Amount { number, unit }) => {
                if number.fract() == 0.0 {
                    write!(f, "{number:.0}.{}", unit.name)
                } else {
                    write!(f, "{number:?}.{}", unit.name)
                }
            }
            Self::List(values) => list(
                f,
                "List",
                values
                    .iter()
                    .map(|value| value.as_ref().map_or("…".into(), Self::to_string)),
            ),
            Self::Set(values) => list(f, "Set", values.iter().map(Self::to_string)),
            Self::Map(entries) => list(
                f,
                "Map",
                entries.iter().map(|(key, value)| format!("{key}, {value}")),
            ),
        }
    }
}
