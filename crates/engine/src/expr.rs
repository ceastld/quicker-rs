//! 有界表达式语法。只编译动作正文中的表达式，变量值与外部输入始终作为数据。
mod methods;
use crate::{Error, Result, Value, value::*};
const MAX_TEXT: usize = 8 * 1024 * 1024;
const MAX_ITEMS: usize = 100_000;
fn too_large() -> Error {
    Error::new("LIMIT", "表达式结果过大")
}
#[derive(Debug)]
pub(crate) enum Member {
    Call {
        optional: bool,
        name: String,
        args: Vec<Expr>,
    },
    Index {
        optional: bool,
        key: Expr,
    },
}

#[derive(Debug)]
pub enum Expr {
    Const(Value),
    Var(String),
    Template(Vec<Expr>),
    Unary(char, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    When(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Chain(Box<Expr>, Vec<Member>),
}
type Read<'a> = dyn FnMut(&str) -> Result<Value> + 'a;

impl Expr {
    pub fn binding(v: &Value) -> Result<Self> {
        if let Some(s) = v.as_str() {
            if let Some(s) = s.strip_prefix("$=") {
                return Self::parse(s);
            }
            if let Some(mut s) = s.strip_prefix("$$") {
                let mut parts = vec![];
                while !s.is_empty() {
                    if let Some(rest) = s.strip_prefix("{{") {
                        parts.push(Self::Const("{".into()));
                        s = rest;
                    } else if let Some(rest) = s.strip_prefix("}}") {
                        parts.push(Self::Const("}".into()));
                        s = rest;
                    } else if let Some((key, rest)) =
                        s.strip_prefix('{').and_then(|v| v.split_once('}'))
                    {
                        parts.push(Self::Var(key.to_owned()));
                        s = rest;
                    } else {
                        let n = s
                            .char_indices()
                            .skip(1)
                            .find(|(_, c)| matches!(c, '{' | '}'))
                            .map_or(s.len(), |(i, _)| i);
                        parts.push(Self::Const(s[..n].into()));
                        s = &s[n..];
                    }
                    if parts.len() > 4096 {
                        return Err(Error::invalid("插值片段过多"));
                    }
                }
                return Ok(Self::Template(parts));
            }
        }
        Ok(Self::Const(v.clone()))
    }

    pub fn parse(s: &str) -> Result<Self> {
        let mut p = Parser { rest: s, nodes: 0 };
        let expr = p.expression(0, 0)?;
        if !p.rest.trim().is_empty() {
            return Err(Error::invalid("表达式末尾有未识别的内容"));
        }
        Ok(expr)
    }

    pub fn eval(&self, read: &mut Read) -> Result<Value> {
        match self {
            Self::Const(v) => Ok(v.clone()),
            Self::Var(k) => read(k),
            Self::Template(parts) => {
                let mut s = String::new();
                for part in parts {
                    s.push_str(&text(&part.eval(read)?));
                    if s.len() > 8 * 1024 * 1024 {
                        return Err(Error::new("LIMIT", "插值结果过长"));
                    }
                }
                Ok(s.into())
            }
            Self::Unary(op, r) => {
                let v = r.eval(read)?;
                if *op == '!' {
                    Ok((!boolean(&v)?).into())
                } else {
                    numeric(number(&v)? * if *op == '-' { -1. } else { 1. })
                }
            }
            Self::Binary(op, l, r) => {
                let a = l.eval(read)?;
                match *op {
                    "&&" => Ok((boolean(&a)? && boolean(&r.eval(read)?)?).into()),
                    "||" => Ok((boolean(&a)? || boolean(&r.eval(read)?)?).into()),
                    "??" => {
                        if a.is_null() {
                            r.eval(read)
                        } else {
                            Ok(a)
                        }
                    }
                    _ => binary(op, a, r.eval(read)?),
                }
            }
            Self::When(c, y, n) => {
                if boolean(&c.eval(read)?)? {
                    y.eval(read)
                } else {
                    n.eval(read)
                }
            }
            Self::Call(name, args) => methods::call(None, name, &arguments(args, read)?),
            Self::Chain(base, members) => {
                let mut current = base.eval(read)?;
                // 空值短路覆盖本段访问链，包含参数和下标；括号外的访问另起一段。
                for member in members {
                    let optional = match member {
                        Member::Call { optional, .. } | Member::Index { optional, .. } => *optional,
                    };
                    if current.is_null() {
                        if optional {
                            return Ok(Value::Null);
                        }
                        return Err(Error::step("不能访问空值的成员或索引"));
                    }
                    current = match member {
                        Member::Index { key, .. } => methods::index(&current, &key.eval(read)?)?,
                        Member::Call { name, args, .. } => {
                            methods::call(Some(current), name, &arguments(args, read)?)?
                        }
                    };
                }
                Ok(current)
            }
        }
    }
}

fn arguments(args: &[Expr], read: &mut Read) -> Result<Vec<Value>> {
    let mut bytes = 0;
    let mut values = Vec::with_capacity(args.len());
    for arg in args {
        let v = arg.eval(read)?;
        bytes += size(&v);
        if bytes > 64 * 1024 * 1024 {
            return Err(too_large());
        }
        values.push(v)
    }
    Ok(values)
}

fn equal(a: &Value, b: &Value) -> bool {
    if a.is_number() && b.is_number() {
        a.as_f64() == b.as_f64()
    } else {
        a == b
    }
}
fn binary(op: &str, a: Value, b: Value) -> Result<Value> {
    match op {
        "+" if a.is_string() || b.is_string() => {
            let mut out = text(&a);
            let suffix = text(&b);
            if out.len().saturating_add(suffix.len()) > MAX_TEXT {
                return Err(too_large());
            }
            out.push_str(&suffix);
            Ok(out.into())
        }
        "==" | "!=" => Ok((equal(&a, &b) == (op == "==")).into()),
        _ => {
            let (x, y) = (number(&a)?, number(&b)?);
            match op {
                "+" => numeric(x + y),
                "-" => numeric(x - y),
                "*" => numeric(x * y),
                "/" => numeric(x / y),
                "%" => numeric(x % y),
                "<" => Ok((x < y).into()),
                ">" => Ok((x > y).into()),
                "<=" => Ok((x <= y).into()),
                ">=" => Ok((x >= y).into()),
                _ => Err(Error::step("不支持的运算符")),
            }
        }
    }
}

struct Parser<'a> {
    rest: &'a str,
    nodes: usize,
}
impl<'a> Parser<'a> {
    fn eat(&mut self, t: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(t) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: &str) -> Result<()> {
        if self.eat(t) {
            Ok(())
        } else {
            Err(Error::invalid(format!("表达式缺少 {t}")))
        }
    }
    fn word(&mut self) -> Result<&'a str> {
        self.rest = self.rest.trim_start();
        let n = self
            .rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        if n == 0 {
            return Err(Error::invalid("表达式缺少名称"));
        }
        let (word, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(word)
    }
    fn args(&mut self, depth: usize) -> Result<Vec<Expr>> {
        self.expect("(")?;
        let mut args = vec![];
        if !self.eat(")") {
            loop {
                args.push(self.expression(0, depth + 1)?);
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(args)
    }
    fn quoted(&mut self, quote: char) -> Result<Expr> {
        let mut chars = self.rest[1..].chars();
        let mut json = String::from("\"");
        while let Some(c) = chars.next() {
            match c {
                c if c == quote => {
                    json.push('"');
                    self.rest = chars.as_str();
                    return serde_json::from_str::<String>(&json)
                        .map(|s| Expr::Const(s.into()))
                        .map_err(|_| Error::invalid("字符串转义无效"));
                }
                '\\' => match chars.next() {
                    Some('\'') => json.push('\''),
                    Some('0') => json.push_str("\\u0000"),
                    Some('a') => json.push_str("\\u0007"),
                    Some('v') => json.push_str("\\u000b"),
                    Some(c) => {
                        json.push('\\');
                        json.push(c)
                    }
                    None => break,
                },
                '"' => json.push_str("\\\""),
                _ => json.push(c),
            }
        }
        Err(Error::invalid("字符串缺少结束引号"))
    }
    fn primary(&mut self, depth: usize) -> Result<Expr> {
        self.rest = self.rest.trim_start();
        if self.eat("(") {
            let expr = self.expression(0, depth + 1)?;
            self.expect(")")?;
            return Ok(expr);
        }
        if self.eat("{") {
            let (key, rest) = self
                .rest
                .split_once('}')
                .ok_or_else(|| Error::invalid("变量引用缺少 }"))?;
            self.rest = rest;
            return Ok(Expr::Var(key.to_owned()));
        }
        let c = self
            .rest
            .chars()
            .next()
            .ok_or_else(|| Error::invalid("表达式不完整"))?;
        if matches!(c, '!' | '+' | '-') {
            self.rest = &self.rest[1..];
            return Ok(Expr::Unary(c, Box::new(self.expression(9, depth + 1)?)));
        }
        if self.eat("@\"") {
            let mut s = String::new();
            loop {
                let (v, rest) = self
                    .rest
                    .split_once('"')
                    .ok_or_else(|| Error::invalid("字符串缺少结束引号"))?;
                s.push_str(v);
                self.rest = rest;
                if !self.rest.starts_with('"') {
                    break;
                }
                self.rest = &self.rest[1..];
                s.push('"');
            }
            return Ok(Expr::Const(s.into()));
        }
        if c.is_ascii_digit()
            || (c == '.' && self.rest.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
        {
            let s = self.rest.as_bytes();
            let mut end = s.iter().take_while(|b| b.is_ascii_digit()).count();
            if s.get(end) == Some(&b'.')
                && (s.get(end + 1).is_none_or(|b| !b.is_ascii_alphabetic())
                    || (matches!(s.get(end + 1), Some(b'e' | b'E'))
                        && s.get(end + 2)
                            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-'))))
            {
                end += 1;
                while s.get(end).is_some_and(u8::is_ascii_digit) {
                    end += 1;
                }
            }
            if matches!(s.get(end), Some(b'e' | b'E')) {
                end += 1;
                if matches!(s.get(end), Some(b'+' | b'-')) {
                    end += 1;
                }
                while s.get(end).is_some_and(u8::is_ascii_digit) {
                    end += 1;
                }
            }
            let raw = &self.rest[..end];
            let value = raw
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| Error::invalid("无效的数值"))?;
            self.rest = &self.rest[end..];
            return Ok(Expr::Const(
                serde_json::from_str(raw).unwrap_or(numeric(value)?),
            ));
        }
        if matches!(c, '\'' | '"') {
            return self.quoted(c);
        }
        let mut word = self.word()?.to_ascii_lowercase();
        if word == "system" {
            self.expect(".")?;
            word = self.word()?.to_ascii_lowercase();
        }
        Ok(match word.as_str() {
            "true" => Expr::Const(true.into()),
            "false" => Expr::Const(false.into()),
            "null" => Expr::Const(Value::Null),
            "math" | "int" | "int32" | "double" | "string" | "convert" | "environment" => {
                self.expect(".")?;
                let method = format!("{}.{}", word, self.word()?.to_ascii_lowercase());
                match method.as_str() {
                    "string.empty" => Expr::Const("".into()),
                    "environment.newline" => Expr::Const("\r\n".into()),
                    "math.pi" => Expr::Const(std::f64::consts::PI.into()),
                    "math.e" => Expr::Const(std::f64::consts::E.into()),
                    _ => Expr::Call(method, self.args(depth)?),
                }
            }
            _ => return Err(Error::invalid("表达式仅支持已知函数和 {变量}")),
        })
    }
    fn expression(&mut self, min: u8, depth: usize) -> Result<Expr> {
        self.nodes += 1;
        if depth > 32 || self.nodes > 128 {
            return Err(Error::invalid("表达式过于复杂"));
        }
        let mut left = self.primary(depth)?;
        let mut members = vec![];
        loop {
            self.nodes += 1;
            if self.nodes > 256 {
                return Err(Error::invalid("表达式过于复杂"));
            }
            let optional = self.eat("?.");
            if optional || self.eat(".") {
                let name = self.word()?.to_ascii_lowercase();
                let args = if self.rest.trim_start().starts_with('(') {
                    self.args(depth)?
                } else {
                    vec![]
                };
                members.push(Member::Call {
                    optional,
                    name,
                    args,
                });
            } else {
                let optional = self.eat("?[");
                if !optional && !self.eat("[") {
                    break;
                }
                let key = self.expression(0, depth + 1)?;
                self.expect("]")?;
                members.push(Member::Index { optional, key });
            }
        }
        if !members.is_empty() {
            left = Expr::Chain(Box::new(left), members)
        }
        const OPS: [(&str, u8); 14] = [
            ("??", 1),
            ("||", 2),
            ("&&", 3),
            ("==", 4),
            ("!=", 4),
            ("<=", 5),
            (">=", 5),
            ("<", 5),
            (">", 5),
            ("+", 6),
            ("-", 6),
            ("*", 7),
            ("/", 7),
            ("%", 7),
        ];
        while let Some(&(op, priority)) = OPS
            .iter()
            .find(|(op, _)| self.rest.trim_start().starts_with(op))
        {
            if priority < min {
                break;
            }
            self.expect(op)?;
            let right = self.expression(priority + u8::from(op != "??"), depth + 1)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        if min == 0 && self.eat("?") {
            let yes = self.expression(0, depth + 1)?;
            self.expect(":")?;
            let no = self.expression(0, depth + 1)?;
            left = Expr::When(Box::new(left), Box::new(yes), Box::new(no));
        }
        Ok(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precedence_lazy_and_strings() {
        for (src, want) in [
            ("1+2*3-4/2", "5"),
            ("true || {missing}", "True"),
            ("null ?? 4", "4"),
            ("false ? {x} : Math.Max(3, int.Parse(\"5\"))", "5"),
            ("{s}.Trim().ToUpper().Substring(1,2)", "BC"),
            ("\"{not a var}\" + {s}.Trim()[0]", "{not a var}a"),
        ] {
            let v = Expr::parse(src)
                .unwrap()
                .eval(&mut |k| {
                    if k == "s" {
                        Ok("  abc ".into())
                    } else {
                        Err(Error::step("missing"))
                    }
                })
                .unwrap();
            assert_eq!(text(&v), want, "{src}");
        }
        for src in ["process.exit()", "1;2", "1/0", "{s}.GetType()"] {
            assert!(
                Expr::parse(src)
                    .and_then(|e| e.eval(&mut |_| Ok("".into())))
                    .is_err()
            );
        }
    }
}
