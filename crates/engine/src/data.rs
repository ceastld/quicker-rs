//! 纯数据步骤。字符数沿用 Quicker 的 UTF-16 语义。
use crate::{
    Error, Result, Value, Values,
    runtime::Params,
    value::{number, numeric},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::sync::LazyLock;

fn bytes(p: &Params, name: &str) -> Result<Vec<u8>> {
    let raw = p.s(name, "");
    let kind = p.s(&format!("{name}contenttype"), "text");
    if kind == "text" {
        return Ok(raw.into_bytes());
    }
    let clean: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let invalid = || Error::step(format!("{name} 编码或格式错误"));
    match kind.as_str() {
        "hex" if clean.is_ascii() && clean.len().is_multiple_of(2) => (0..clean.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).map_err(|_| invalid()))
            .collect(),
        "base64" => STANDARD.decode(clean).map_err(|_| invalid()),
        _ => Err(invalid()),
    }
}
fn digest(p: &Params) -> Result<Value> {
    let src = bytes(p, "input")?;
    let keyed = match p.s("operation", "hash_hmac").as_str() {
        "hash" => false,
        "hash_hmac" => true,
        _ => return Err(Error::step("只支持摘要与 HMAC")),
    };
    let alg = if keyed {
        p.s("hmacalgorithm", "HMACSHA1")
    } else {
        p.s("hashtype", "MD5")
    }
    .to_ascii_uppercase();
    macro_rules! digest {
        ($ty:ty) => {
            if keyed {
                let mut h = Hmac::<$ty>::new_from_slice(&bytes(p, "key")?)
                    .map_err(|_| Error::step("密钥无效"))?;
                h.update(&src);
                h.finalize().into_bytes().to_vec()
            } else {
                <$ty>::digest(&src).to_vec()
            }
        };
    }
    let out = match alg.strip_prefix("HMAC").unwrap_or(&alg) {
        "MD5" => digest!(md5::Md5),
        "SHA1" => digest!(sha1::Sha1),
        "SHA256" => digest!(Sha256),
        "SHA384" => digest!(Sha384),
        "SHA512" => digest!(Sha512),
        _ => return Err(Error::step("摘要算法不支持")),
    };
    let hex: String = out.iter().map(|b| format!("{b:02x}")).collect();
    Ok(
        json!({"resultHex":hex.to_ascii_uppercase(),"resultLowerHex":hex,
        "resultBase64":STANDARD.encode(&out),"resultText":String::from_utf8_lossy(&out)}),
    )
}

fn numbers(p: &Params) -> Result<Value> {
    let op = p.s("operation", "toString");
    if op == "baseConversion" {
        let input = p.s("srcnumberstr", "0").trim().to_ascii_lowercase();
        let raw = input.strip_prefix(['+', '-']).unwrap_or(&input);
        let base = match p.i("srcbase", 0)? {
            0 if raw.chars().all(|c| matches!(c, '0' | '1')) => 2,
            0 if raw.starts_with("0x") || raw.chars().any(|c| ('a'..='f').contains(&c)) => 16,
            0 => 10,
            b @ (2 | 8 | 10 | 16) => b as u32,
            _ => return Err(Error::step("进制必须为 2、8、10 或 16")),
        };
        let prefix = match base {
            2 => "0b",
            8 => "0o",
            16 => "0x",
            _ => "",
        };
        let raw = raw.strip_prefix(prefix).unwrap_or(raw);
        let n = i64::from_str_radix(raw, base)
            .ok()
            .filter(|n| {
                n.unsigned_abs() <= 9_007_199_254_740_991
                    && raw.chars().all(|ch| ch.is_ascii_hexdigit())
            })
            .ok_or_else(|| Error::step("数字格式错误或超出安全范围"))?;
        let n = if input.starts_with('-') { -n } else { n };
        return Ok(
            json!({"rtnInteger":n,"resultHex":format!("{n:X}"),"resultBin":format!("{n:b}"),"resultOctal":format!("{n:o}")}),
        );
    }
    let x =
        p.0.get("srcnumber")
            .map(number)
            .transpose()?
            .unwrap_or_default();
    let (digits, mode) = match op.as_str() {
        "toInteger" => (0, p.s("tointegermethod", "Round45")),
        "toString" => (p.i("decimalplace", 2)?, p.s("roundingmethod", "Round45")),
        _ => return Err(Error::step("未知数字操作")),
    };
    if !(0..=15).contains(&digits) {
        return Err(Error::step("小数位数应为 0 至 15"));
    }
    let scale = 10f64.powi(digits as i32);
    let round = |n: f64| -> Result<f64> {
        let y = n * scale;
        if !y.is_finite() {
            return Err(Error::step("数值超出范围"));
        }
        Ok(match mode.as_str() {
            "Round" => y.round_ties_even(),
            "Round45" => y.round(),
            "Truncate" => y.trunc(),
            "Floor" => y.floor(),
            "Ceiling" => y.ceil(),
            _ => return Err(Error::step("未知舍入方式")),
        } / scale)
    };
    if op == "toInteger" {
        return Ok(json!({"rtnInteger":numeric(round(x)?)?}));
    }
    let d = digits as usize;
    let f = format!("{:.d$}", round(x)?);
    let (whole, frac) = f.split_once('.').unwrap_or((&f, ""));
    let mut grouped = String::new();
    for (i, ch) in whole.char_indices() {
        if i > 0 && !whole[..i].ends_with('-') && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',')
        }
        grouped.push(ch);
    }
    if d > 0 {
        grouped.push('.');
        grouped.push_str(frac)
    }
    Ok(json!({"rtnF":f,"rtnN":grouped,"rtnPercent":format!("{:.d$}%",round(x*100.)?)}))
}

fn color(p: &Params) -> Result<Value> {
    if p.s("type", "fromString") != "fromString" {
        return Err(Error::step("仅支持从文本读取颜色"));
    }
    let s = p.s("colorstr", "").trim().to_ascii_lowercase();
    let invalid = || Error::step("颜色应为 #RRGGBB、#AARRGGBB、rgb 或 rgba");
    let [a, r, g, b] = if let Some(hex) = s.strip_prefix('#') {
        if !matches!(hex.len(), 6 | 8) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let mut v = u32::from_str_radix(hex, 16)
            .map_err(|_| invalid())?
            .to_be_bytes();
        if hex.len() == 6 {
            v[0] = 255
        }
        v
    } else {
        let (func, raw) = s
            .strip_suffix(')')
            .and_then(|s| s.split_once('('))
            .ok_or_else(invalid)?;
        let v: Vec<_> = raw.split(',').map(str::trim).collect();
        if !matches!((func, v.len()), ("rgb", 3) | ("rgba", 4)) {
            return Err(invalid());
        }
        let a = v
            .get(3)
            .unwrap_or(&"1")
            .parse::<f64>()
            .ok()
            .filter(|a| (0.0..=1.).contains(a))
            .ok_or_else(invalid)?;
        let c = |i: usize| v[i].parse::<u8>().map_err(|_| invalid());
        [(a * 255.).round() as u8, c(0)?, c(1)?, c(2)?]
    };
    let rgb = format!("{r},{g},{b}");
    let unit = |v: u8| (v as f64 / 255. * 1000.).round() / 1000.;
    let text = match p.s("format", "HEX_RGB").as_str() {
        "HEX_RGB" => format!("#{r:02X}{g:02X}{b:02X}"),
        "HEX_ARGB" => format!("#{a:02X}{r:02X}{g:02X}{b:02X}"),
        "rgb" => format!("rgb({rgb})"),
        "rgba" => format!("rgba({rgb},{})", unit(a)),
        "DOT_RGB" => rgb,
        "DOT_RGBA" => format!("{rgb},{a}"),
        "DOT_ARGB" => format!("{a},{rgb}"),
        "float_rgba" => format!("{},{},{},{}", unit(r), unit(g), unit(b), unit(a)),
        _ => return Err(Error::step("未知颜色格式")),
    };
    let [x, y, z] = [r, g, b].map(|v| v as f64 / 255.);
    let high = x.max(y).max(z);
    let low = x.min(y).min(z);
    let delta = high - low;
    let l = (high + low) / 2.;
    let hue = if delta == 0. {
        0.
    } else if high == x {
        (y - z) / delta
    } else if high == y {
        2. + (z - x) / delta
    } else {
        4. + (x - y) / delta
    };
    Ok(
        json!({"A":a,"R":r,"G":g,"B":b,"Hue":(hue*60.).rem_euclid(360.),
      "HslL":l,"HslS":if delta==0.{0.}else{delta/(1.-(2.*l-1.).abs())},
      "HsvV":high,"HsvS":if high==0.{0.}else{delta/high},"textValue":text}),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn word() -> u32 {
    rand::random()
}
#[cfg(target_arch = "wasm32")]
fn word() -> u32 {
    unsafe extern "C" {
        fn random_word() -> u32;
    }
    // SAFETY: Worker 只返回一个无符号整数。
    unsafe { random_word() }
}
fn guid(p: &Params) -> Result<String> {
    let mut b = [0; 16];
    for part in b.chunks_exact_mut(4) {
        part.copy_from_slice(&word().to_be_bytes())
    }
    b[6] = (b[6] & 15) | 0x40;
    b[8] = (b[8] & 63) | 0x80;
    let s = format!("{:032x}", u128::from_be_bytes(b));
    let d = format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    );
    let result = match p.s("format", "D").as_str() {
        "D" => d,
        "N" => s,
        "B" => format!("{{{d}}}"),
        "P" => format!("({d})"),
        _ => return Err(Error::step("GUID 支持 D、N、B、P 格式")),
    };
    Ok(if p.b("upper", false)? {
        result.to_ascii_uppercase()
    } else {
        result
    })
}
pub fn execute(op: &str, p: &Params) -> Result<Values> {
    let result = match op {
        "numberprocess" => numbers(p)?,
        "enc" => digest(p)?,
        "color" => color(p)?,
        "newguid" => json!({"output":guid(p)?}),
        "randomnum" => {
            let lo = p.i("min", 0)?;
            let hi = p.i("max", 100)?;
            let width = hi
                .checked_sub(lo)
                .filter(|n| *n > 0 && *n <= i64::from(u32::MAX))
                .ok_or_else(|| Error::step("随机数范围应为正且不超过 4294967295"))?
                as u32;
            let mut bits = word();
            while bits < width.wrapping_neg() % width {
                bits = word()
            }
            json!({"output":lo+i64::from(bits%width)})
        }
        "textcounter" => {
            static HIDDEN: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"[\s\p{Cc}\p{Cf}]").unwrap());
            static HAN: LazyLock<regex::Regex> =
                LazyLock::new(|| regex::Regex::new(r"\p{Han}").unwrap());
            let s = p.s("content", "");
            let n = s.encode_utf16().count();
            let hidden: usize = HIDDEN
                .find_iter(&s)
                .map(|m| m.as_str().encode_utf16().count())
                .sum();
            json!({"line":usize::from(!s.is_empty())+s.matches('\n').count(),"char":n,"visableChar":n-hidden,"cnChar":HAN.find_iter(&s).count()})
        }
        "charinfo" => {
            let code = p
                .s("char", "中")
                .chars()
                .next()
                .ok_or_else(|| Error::step("请输入字符"))? as u32;
            json!({"unicodeNum":code,"unicodeHex":format!("{code:X}")})
        }
        _ => unreachable!(),
    };
    let Value::Object(map) = result else {
        unreachable!()
    };
    Ok(map)
}
