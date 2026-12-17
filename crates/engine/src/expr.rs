//! 有界表达式语法。只编译动作正文中的表达式，变量值与外部输入始终作为数据。
use crate::{Error, Result, Value, value::*};

#[derive(Debug)]
pub enum Expr {
    Const(Value),
    Var(String),
    Template(Vec<Expr>),
    Unary(char, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    When(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Option<Box<Expr>>, String, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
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
            Self::Index(v, i) => {
                let v = v.eval(read)?;
                let i = i.eval(read)?;
                let item = if let Some(k) = i.as_str() {
                    v.get(k).cloned()
                } else {
                    let index = int(&i)? as usize;
                    if let Some(s) = v.as_str() {
                        s.chars().nth(index).map(|c| c.to_string().into())
                    } else {
                        v.get(index).cloned()
                    }
                };
                item.ok_or_else(|| Error::step("索引越界或键不存在"))
            }
            Self::Call(obj, name, args) => {
                let obj = obj.as_ref().map(|o| o.eval(read)).transpose()?;
                let args = args
                    .iter()
                    .map(|a| a.eval(read))
                    .collect::<Result<Vec<_>>>()?;
                call(obj, name, &args)
            }
        }
    }
}

fn binary(op: &str, a: Value, b: Value) -> Result<Value> {
    match op {
        "+" if a.is_string() || b.is_string() => Ok((text(&a) + &text(&b)).into()),
        "==" | "!=" => {
            let eq = if a.is_number() && b.is_number() {
                number(&a)? == number(&b)?
            } else {
                a == b
            };
            Ok((eq == (op == "==")).into())
        }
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

fn call(obj: Option<Value>, name: &str, args: &[Value]) -> Result<Value> {
    let unsupported = || Error::step(format!("不支持的表达式方法或参数 {name}"));
    if let Some(obj) = obj {
        if args.is_empty() && matches!(name, "length" | "count") {
            return Ok(match &obj {
                Value::Array(a) => a.len(),
                Value::Object(o) => o.len(),
                Value::String(s) => s.encode_utf16().count(),
                _ => return Err(unsupported()),
            }
            .into());
        }
        let s = text(&obj);
        return Ok(match (name, args) {
            ("trim", []) => s.trim().into(),
            ("trimstart", []) => s.trim_start().into(),
            ("trimend", []) => s.trim_end().into(),
            ("toupper", []) => s.to_uppercase().into(),
            ("tolower", []) => s.to_lowercase().into(),
            ("tostring", []) => s.into(),
            ("contains", [v]) => s.contains(&text(v)).into(),
            ("startswith", [v]) => s.starts_with(&text(v)).into(),
            ("endswith", [v]) => s.ends_with(&text(v)).into(),
            ("replace", [from, to]) => replace(&s, &text(from), &text(to))?.into(),
            ("substring", [start]) | ("substring", [start, _]) => {
                let i = int(start)? as usize;
                let len = s.chars().count();
                let n = if args.len() == 2 {
                    int(&args[1])? as usize
                } else {
                    len.saturating_sub(i)
                };
                if i > len || n > len - i {
                    return Err(Error::step("子串越界"));
                }
                s.chars().skip(i).take(n).collect::<String>().into()
            }
            _ => return Err(unsupported()),
        });
    }
    match (name, args) {
        ("int.parse", [v]) => Ok(int(v)?.into()),
        ("double.parse", [v]) => numeric(number(v)?),
        ("string.isnullorempty", [v]) => Ok(text(v).is_empty().into()),
        ("string.isnullorwhitespace", [v]) => Ok(text(v).trim().is_empty().into()),
        ("math.max", [a, b]) => numeric(number(a)?.max(number(b)?)),
        ("math.min", [a, b]) => numeric(number(a)?.min(number(b)?)),
        ("math.pow", [a, b]) => numeric(number(a)?.powf(number(b)?)),
        ("math.abs", [a]) => numeric(number(a)?.abs()),
        ("math.round", [a]) => numeric(number(a)?.round_ties_even()),
        ("math.round", [a, b]) => {
            let digits = int(b)?;
            if !(0..=15).contains(&digits) {
                return Err(unsupported());
            }
            let scale = 10_f64.powi(digits as i32);
            numeric((number(a)? * scale).round_ties_even() / scale)
        }
        _ => Err(unsupported()),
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
        if c.is_ascii_digit() {
            let s = self.rest.as_bytes();
            let mut end = s.iter().take_while(|b| b.is_ascii_digit()).count();
            if s.get(end) == Some(&b'.') && s.get(end + 1).is_some_and(u8::is_ascii_digit) {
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
            let v = serde_json::from_str(&self.rest[..end])
                .map_err(|_| Error::invalid("无效的数值"))?;
            self.rest = &self.rest[end..];
            return Ok(Expr::Const(v));
        }
        if c == '"' {
            let mut it = serde_json::Deserializer::from_str(self.rest).into_iter::<Value>();
            let v = it
                .next()
                .unwrap()
                .map_err(|_| Error::invalid("无效的数字或字符串"))?;
            self.rest = &self.rest[it.byte_offset()..];
            return Ok(Expr::Const(v));
        }
        let word = self.word()?.to_ascii_lowercase();
        Ok(match word.as_str() {
            "true" => Expr::Const(true.into()),
            "false" => Expr::Const(false.into()),
            "null" => Expr::Const(Value::Null),
            "math" | "int" | "double" | "string" => {
                self.expect(".")?;
                let method = format!("{}.{}", word, self.word()?.to_ascii_lowercase());
                Expr::Call(None, method, self.args(depth)?)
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
        loop {
            self.nodes += 1;
            if self.nodes > 256 {
                return Err(Error::invalid("表达式过于复杂"));
            }
            if self.eat(".") {
                let name = self.word()?.to_ascii_lowercase();
                let args = if self.rest.trim_start().starts_with('(') {
                    self.args(depth)?
                } else {
                    vec![]
                };
                left = Expr::Call(Some(Box::new(left)), name, args);
            } else if self.eat("[") {
                let key = self.expression(0, depth + 1)?;
                self.expect("]")?;
                left = Expr::Index(Box::new(left), Box::new(key));
            } else {
                break;
            }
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
